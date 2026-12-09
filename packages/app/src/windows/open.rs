//! Opening workspace windows: fresh, restored, empty, or replacing the
//! window that initiated the open.

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;
use daruda_store::project::{ProjectState, WorkspaceState};
use gpui::{App, WindowOptions, prelude::*};

use super::{build_window_options, try_update_workspace_window};
use crate::window_registry::WindowRegistry;
use crate::workspace::Workspace;

/// Where to land a project opened via File menu / recent list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenMode {
    /// Close the currently-open workspace window(s) after the new
    /// one finishes opening. Used by the recent-list menu items
    /// (File > Open Recent) which conceptually replace the active
    /// project. The first-class `Open…` action now routes through
    /// [`super::prompt_and_open_folder_with_policy`] instead.
    ReplaceCurrent,
    /// Leave existing windows alone; just add another. Selected via
    /// the `… in New Window` menu siblings and the
    /// `OpenFolderInNewWindow` action.
    NewWindow,
}

/// Open a workspace window for the new UUID-keyed schema.
///
/// - `saved = Some((workspace, projects))` — restore an existing
///   workspace (recent list, startup, OpenRecent menu); `project` is
///   ignored.
/// - `saved = None, project = Some(_)` — fresh workspace seeded with
///   one project (folder picker, "New Window" path).
/// - `saved = None, project = None` — fully empty workspace
///   (`NewEmptyWindow`).
pub(crate) fn open_workspace_window(
    config: std::sync::Arc<daruda_config::Config>,
    saved: Option<(WorkspaceState, Vec<ProjectState>)>,
    project: Option<daruda_store::project::Project>,
    window_opts: WindowOptions,
    cx: &mut App,
) {
    try_open_workspace_window(config, saved, project, window_opts, cx).unwrap();
}

/// Fallible counterpart for callers that must report an unavailable host.
pub(crate) fn try_open_workspace_window(
    config: std::sync::Arc<daruda_config::Config>,
    saved: Option<(WorkspaceState, Vec<ProjectState>)>,
    project: Option<daruda_store::project::Project>,
    mut window_opts: WindowOptions,
    cx: &mut App,
) -> anyhow::Result<gpui::AnyWindowHandle> {
    // Apply saved window geometry before opening so the new window
    // spawns at its previous position/size instead of the default.
    if let Some((ws, _)) = saved.as_ref()
        && ws.window.is_valid()
    {
        let (bounds, display) = crate::window_placement::restored_placement(&ws.window, cx);
        window_opts.window_bounds = Some(bounds);
        window_opts.display_id = display;
    }

    cx.open_window(window_opts, |window, cx| {
        let workspace: gpui::Entity<Workspace> = cx.new(|cx| {
            #[cfg(not(test))]
            let data_dir = daruda_store::persistence::default_data_dir();
            #[cfg(test)]
            let data_dir =
                std::env::temp_dir().join(format!("daruda-host-{}", uuid::Uuid::new_v4()));
            // Mirror the legacy split: when restoring, build the
            // workspace without an initial project (restore will
            // populate `self.projects`); otherwise seed with the
            // caller-supplied project (or None for an empty window).
            let seed = if saved.is_some() { None } else { project };
            #[cfg(not(test))]
            let mut ws = Workspace::new_with_project(&config, seed, data_dir, window, cx);
            #[cfg(test)]
            let mut ws = Workspace::new_with_project_for_test(&config, seed, data_dir, window, cx);
            if let Some((ws_state, project_states)) = saved {
                ws.restore_from_disk(&ws_state, &project_states, window, cx);
            }
            ws
        });
        #[cfg(test)]
        WindowRegistry::register(window.window_handle(), workspace.downgrade(), cx);
        cx.new(|cx| gpui_component::Root::new(workspace, window, cx))
    })
    .map(Into::into)
}

/// Open an empty workspace, which paints Landing, under the live config.
///
/// Reads `SettingsStore` rather than a captured config because its callers
/// run long after startup; the `Config::load` fallback covers a reopen that
/// fires before `globals::init_all` registered the store.
pub(crate) fn open_empty_workspace_window(cx: &mut App) -> anyhow::Result<gpui::AnyWindowHandle> {
    let config = if cx.has_global::<crate::settings_store::SettingsStore>() {
        crate::settings_store::SettingsStore::global(cx).user_arc()
    } else {
        std::sync::Arc::new(daruda_config::Config::load())
    };
    let opts = build_window_options(&config);
    try_open_workspace_window(config, None, None, opts, cx)
}

/// Show Settings when no workspace window was there to answer the action.
///
/// On macOS `QuitMode::Default` resolves to `Explicit`, so the app outlives
/// its last window and the menu bar's Settings… is then dispatched with no
/// window at all. A workspace window that exists but is not key (all of them
/// minimised) is reused; with none, an empty one is opened to host the view.
pub(crate) fn open_settings_in_some_workspace(
    section: daruda_config::BuiltinSection,
    cx: &mut App,
) {
    let target = match WindowRegistry::active_workspace(cx)
        .or_else(|| WindowRegistry::first_workspace(cx))
    {
        Some(target) => Some(target),
        None => match open_empty_workspace_window(cx) {
            Ok(handle) => WindowRegistry::workspace_for_window(handle, cx).map(|ws| (handle, ws)),
            Err(e) => {
                LogWriter::log(
                    ErrorReport::new("Failed to open a window to host Settings")
                        .severity(ErrorSeverity::Error)
                        .at(file!(), line!())
                        .message(format!("{e}"))
                        .dedup("settings.open_fallback.window")
                        .build(),
                );
                return;
            }
        },
    };
    let Some((handle, workspace)) = target else {
        return;
    };
    try_update_workspace_window(handle, cx, "open_settings_fallback", move |window, cx| {
        crate::platform::desktop::activate(window);
        let action = crate::workspace::OpenSettings(section);
        if let Err(e) = workspace.update(cx, |ws, cx| ws.on_open_settings(&action, window, cx)) {
            LogWriter::log(
                ErrorReport::new("Failed to open Settings")
                    .severity(ErrorSeverity::Warning)
                    .at(file!(), line!())
                    .message(format!("{e}"))
                    .dedup("settings.open_fallback.workspace")
                    .build(),
            );
        }
    });
}

/// Return the handle of the window that should be closed when a
/// `ReplaceCurrent` open fires. Every window that can initiate one is a
/// registered Workspace, including the empty one showing Landing, so the
/// registry is the whole answer.
pub(super) fn active_window_to_close(cx: &App) -> Option<gpui::AnyWindowHandle> {
    WindowRegistry::active_workspace_handle(cx)
}

/// Open a workspace window and, if `mode == ReplaceCurrent`, close
/// `window_to_close` on the next tick. Passing `None` skips the
/// close step (used when there is no initiating window to replace).
/// An empty workspace showing Landing is a valid target like any other:
/// replacing it is what keeps a recent-row click from leaving it behind.
pub(crate) fn open_project_with_mode(
    config: std::sync::Arc<daruda_config::Config>,
    saved: Option<(WorkspaceState, Vec<ProjectState>)>,
    project: Option<daruda_store::project::Project>,
    opts: WindowOptions,
    mode: OpenMode,
    window_to_close: Option<gpui::AnyWindowHandle>,
    cx: &mut App,
) {
    // Identify the window to replace before opening the new one so
    // the handle definitely refers to the initiating window, not the
    // newcomer. Only act in ReplaceCurrent mode.
    let target = if mode == OpenMode::ReplaceCurrent {
        window_to_close
    } else {
        None
    };
    open_workspace_window(config, saved, project, opts, cx);
    let Some(handle) = target else {
        return;
    };
    // Sequencing assumption: `open_workspace_window` runs synchronously
    // and has already queued the new window before we spawn here, so
    // `remove_window` on the next tick targets only the captured handle,
    // never the newcomer.
    cx.spawn(async move |cx| {
        // SILENT-OK: window or process may exit during async picker / close-loop / registry iteration
        cx.update(|cx| {
            // SILENT-OK: window or process may exit during async picker / close-loop / registry iteration
            let _ = cx.update_window(handle, |_, window, _| {
                window.remove_window();
            });
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn replace_current_closes_only_the_initiating_window(cx: &mut TestAppContext) {
        crate::test_support::init_gpui_component(cx);
        let config = std::sync::Arc::new(daruda_config::Config::default());
        let initiating = cx.update(|cx| {
            let opts = build_window_options(&config);
            try_open_workspace_window(config.clone(), None, None, opts, cx).unwrap()
        });
        let bystander = cx.update(|cx| {
            let opts = build_window_options(&config);
            try_open_workspace_window(config.clone(), None, None, opts, cx).unwrap()
        });
        cx.update(|cx| {
            let opts = build_window_options(&config);
            open_project_with_mode(
                config.clone(),
                None,
                None,
                opts,
                OpenMode::ReplaceCurrent,
                Some(initiating),
                cx,
            );
        });
        cx.run_until_parked();
        let open = cx.update(|cx| cx.windows());
        assert_eq!(open.len(), 2, "the newcomer replaces the initiating window");
        assert!(!open.contains(&initiating));
        assert!(open.contains(&bystander));
    }
}
