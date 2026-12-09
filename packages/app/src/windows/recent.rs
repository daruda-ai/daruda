//! Reopening a workspace from the recent list.

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;
use daruda_store::project::WorkspaceUuid;
use gpui::App;

use super::open::active_window_to_close;
use super::open_guard::OpenGuard;
use super::{OpenMode, build_window_options, open_project_with_mode, try_update_workspace_window};
use crate::window_registry::WindowRegistry;

/// Open the recent project at `idx`. Missing index / stale workspace
/// is a silent no-op (matches macOS conventions for stale Open
/// Recent). `mode` controls whether the active workspace window is
/// closed after the new one opens.
pub(crate) fn open_recent_idx(
    idx: usize,
    recent: std::sync::Arc<Vec<daruda_store::project::RecentEntry>>,
    config: std::sync::Arc<daruda_config::Config>,
    mode: OpenMode,
    cx: &mut App,
) {
    let Some(entry) = recent.get(idx) else {
        return;
    };
    open_recent_uuid(entry.workspace_uuid, config, mode, cx);
}

/// Open the workspace `uuid` names. The identity-keyed entry point: the
/// Landing view dispatches this so a row's label and the workspace it opens
/// cannot disagree, which indexing a separately-loaded list can.
///
/// Missing / stale workspace is a silent no-op that prunes the recent row
/// (matches macOS conventions for stale Open Recent).
pub(crate) fn open_recent_uuid(
    uuid: WorkspaceUuid,
    config: std::sync::Arc<daruda_config::Config>,
    mode: OpenMode,
    cx: &mut App,
) {
    // Held to the end of this synchronous flow; every return releases it.
    let Some(_open) = OpenGuard::try_enter() else {
        return;
    };
    // A workspace is one on-disk record, so opening a second window onto it
    // would give two live `Workspace`s one uuid and let the last save win —
    // an emptied one can erase the projects the other still holds. Focus the
    // window that already has it instead. Clicking a Landing row for the
    // window you are in lands here too, and correctly does nothing.
    if let Some(open) = WindowRegistry::workspace_window_for_uuid(uuid, cx) {
        crate::platform::desktop::activate_handle(open, cx);
        return;
    }
    let initiating_window = active_window_to_close(cx);
    let store = crate::workspace_storage::current(cx);
    let saved = match store.load_complete_workspace(uuid) {
        Ok(saved) => saved,
        Err(error) => {
            report_restore_failure(error, cx);
            return;
        }
    };
    let Some((ws_state, project_states)) = saved else {
        // Stale recent entry — prune and bail. The user perceives
        // this as the menu row vanishing on next refresh.
        let mut entries = store.load_recent();
        entries.retain(|e| e.workspace_uuid != uuid);
        if let Err(e) = store.save_recent(&entries) {
            LogWriter::log(
                ErrorReport::new("Failed to prune stale recent entry")
                    .severity(ErrorSeverity::Warning)
                    .from_error(&e)
                    .at(file!(), line!())
                    .with_context("workspace_uuid", uuid.as_inner().to_string())
                    .dedup("recent.prune_missing")
                    .build(),
            );
        }
        crate::menus::refresh_recent_menu(cx);
        return;
    };
    let opts = build_window_options(&config);
    open_project_with_mode(
        config.clone(),
        Some((ws_state, project_states)),
        None,
        opts,
        mode,
        initiating_window,
        cx,
    );
    crate::menus::refresh_recent_menu(cx);
}

pub(crate) fn report_restore_failure(error: std::io::Error, cx: &mut App) {
    let report = ErrorReport::new(crate::surface::strings::error::workspace_recovery_failed())
        .severity(ErrorSeverity::Error)
        .from_error(&error)
        .at(file!(), line!())
        .dedup("workspace.restore.failed")
        .build();
    LogWriter::log(report.clone());
    cx.defer(move |cx| {
        if let Some((handle, workspace)) =
            WindowRegistry::active_workspace(cx).or_else(|| WindowRegistry::first_workspace(cx))
        {
            try_update_workspace_window(handle, cx, "workspace.restore.failure", move |_, cx| {
                if let Err(error) = workspace.update(cx, |ws, cx| ws.report_error(report, cx)) {
                    LogWriter::log(
                        ErrorReport::new("Cannot display workspace recovery error")
                            .message(error.to_string())
                            .at(file!(), line!())
                            .build(),
                    );
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    /// The already-open branch returns early, which is the path a manual
    /// release could miss: the open flow must be free again afterwards.
    ///
    /// This is the only test that claims the process-wide flag, so parallel
    /// tests cannot hold it; `open_guard`'s own tests use private flags.
    #[gpui::test]
    fn reopening_an_open_workspace_focuses_it_and_frees_the_open_flow(cx: &mut TestAppContext) {
        crate::test_support::init_gpui_component(cx);
        let config = std::sync::Arc::new(daruda_config::Config::default());
        let handle = cx.update(|cx| {
            let opts = build_window_options(&config);
            super::super::try_open_workspace_window(config.clone(), None, None, opts, cx).unwrap()
        });
        let uuid = cx.update(|cx| {
            WindowRegistry::workspace_for_window(handle, cx)
                .and_then(|ws| ws.upgrade())
                .map(|ws| ws.read(cx).uuid())
                .expect("the opened window is a registered workspace")
        });
        cx.update(|cx| open_recent_uuid(uuid, config.clone(), OpenMode::NewWindow, cx));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| cx.windows()),
            vec![handle],
            "no second window"
        );
        assert!(
            OpenGuard::try_enter().is_some(),
            "the early return must release the open flow"
        );
    }
}
