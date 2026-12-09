//! Opening a folder: the async folder picker, the window-open policy it
//! answers to, and the chooser modal for the `Ask` policy.

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;
use gpui::{App, prelude::*};

use super::open::active_window_to_close;
use super::open_guard::OpenGuard;
use super::{
    OpenMode, build_window_options, open_project_with_mode, open_workspace_window,
    try_update_workspace_window,
};
use crate::window_registry::WindowRegistry;

/// Folder-picker entry point used by `OpenFolderInNewWindow` and the
/// recent-list menu items — both want a fresh window regardless of
/// any workspace-level policy. The [`OpenGuard`] travels with the
/// async picker so a rapid second trigger cannot sweep the window the
/// first one just created.
pub(crate) fn prompt_and_open_folder(
    config: std::sync::Arc<daruda_config::Config>,
    mode: OpenMode,
    cx: &mut App,
) {
    let Some(open) = OpenGuard::try_enter() else {
        return;
    };
    // Capture the initiating window before the async picker so that
    // ReplaceCurrent closes only this window, not every open workspace.
    let initiating_window = active_window_to_close(cx);
    let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |cx| {
        let selected = paths.await;
        cx.update(move |cx| {
            if let Ok(Ok(Some(paths))) = selected
                && let Some(path) = paths.first()
            {
                // Policy B: the same root may legitimately appear in
                // multiple windows (each share the on-disk
                // `ProjectState` via UUID reuse). This entry point —
                // `OpenFolderInNewWindow` / recent-list menu — wants a
                // fresh window regardless of any workspace-level
                // policy, so no cross-window dedup branch fires here.
                let project = daruda_store::project::Project::from_path(path);
                let opts = build_window_options(&config);
                open_project_with_mode(
                    config.clone(),
                    None,
                    Some(project),
                    opts,
                    mode,
                    initiating_window,
                    cx,
                );
                crate::menus::refresh_recent_menu(cx);
            }
            drop(open);
        });
    })
    .detach();
}

/// Policy-driven entry point for the `cmd-o` Open Project action.
///
/// Prompts the user for a folder, then dispatches based on the active
/// workspace's `WindowOpenPolicy`:
///   - `AddHere` → call `Workspace::add_project` on the active window
///     (same-window dedup is enforced inside the `AddHere` path);
///   - `NewWindow` → open a fresh window;
///   - `Ask` → surface the [`OpenProjectModal`] chooser.
///
/// **No active workspace** — open a fresh window (the `NewWindow`
/// branch).
///
/// Policy B: the same root may legitimately appear in multiple windows
/// (each share the on-disk `ProjectState` via UUID reuse), so no
/// cross-window dedup branch fires here.
///
/// [`OpenProjectModal`]: crate::workspace::open_project_modal::OpenProjectModal
pub(crate) fn prompt_and_open_folder_with_policy(
    config: std::sync::Arc<daruda_config::Config>,
    cx: &mut App,
) {
    let Some(open) = OpenGuard::try_enter() else {
        return;
    };
    let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |cx| {
        let selected = paths.await;
        cx.update(move |cx| {
            if let Ok(Ok(Some(paths))) = selected
                && let Some(path) = paths.first()
            {
                handle_picked_folder(config.clone(), path.clone(), cx);
            }
            // The `Ask` chooser outlives this: the guard spans the async
            // picker only, so an unanswered modal cannot block Open… and
            // Open Recent in every window.
            drop(open);
        });
    })
    .detach();
}

/// Synchronous dispatcher for a picked folder. Splits the policy
/// decision tree from the async picker so the same logic can be
/// re-used by tests / the chooser modal's submit callback.
fn handle_picked_folder(
    config: std::sync::Arc<daruda_config::Config>,
    path: std::path::PathBuf,
    cx: &mut App,
) {
    let Some((handle, weak)) = WindowRegistry::active_workspace(cx) else {
        open_new_workspace_for_path(config, &path, cx);
        return;
    };
    // An empty workspace is the Landing state, where the policy question
    // ("add here or open a new window?") has nothing to weigh — there is
    // no occupant to displace. Answer it here so `Ask` doesn't pop a
    // chooser over a window holding nothing.
    if workspace_is_empty(handle, &weak, cx) {
        add_path_to_workspace(handle, &weak, path, cx);
        return;
    }
    let policy = workspace_policy(handle, &weak, cx);
    match policy {
        daruda_store::project::WindowOpenPolicy::AddHere => {
            // Policy B allows the same root in multiple windows, but
            // adding it twice to the *same* window would render the
            // folder twice. Focus the active window if its workspace
            // already owns this root; otherwise add.
            if workspace_has_root(handle, &weak, &path, cx) {
                crate::platform::desktop::activate_handle(handle, cx);
                return;
            }
            add_path_to_workspace(handle, &weak, path, cx);
        }
        daruda_store::project::WindowOpenPolicy::NewWindow => {
            open_new_workspace_for_path(config, &path, cx);
        }
        daruda_store::project::WindowOpenPolicy::Ask => {
            open_chooser_modal(config, handle, weak, path, cx);
        }
    }
}

/// External launch requests follow the same project-open policy as the picker.
pub(crate) fn open_requested_directory(
    config: std::sync::Arc<daruda_config::Config>,
    path: std::path::PathBuf,
    cx: &mut App,
) {
    handle_picked_folder(config, path, cx);
}

/// Read the active workspace's [`WindowOpenPolicy`] through its
/// `WeakEntity`. Falls back to [`WindowOpenPolicy::default()`] (`Ask`)
/// when the entity is gone or the read fails.
fn workspace_policy(
    handle: gpui::AnyWindowHandle,
    weak: &gpui::WeakEntity<crate::workspace::Workspace>,
    cx: &mut App,
) -> daruda_store::project::WindowOpenPolicy {
    let weak = weak.clone();
    cx.update_window(handle, |_, _, cx_w| {
        weak.upgrade()
            .map(|ws| ws.read(cx_w).window_open_policy())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

/// True when the workspace referenced by `weak` holds no projects — the
/// Landing state. Returns `false` if the entity is gone or the read
/// fails, which routes the caller back through the normal policy path
/// rather than silently adding to a window that may not be there.
fn workspace_is_empty(
    handle: gpui::AnyWindowHandle,
    weak: &gpui::WeakEntity<crate::workspace::Workspace>,
    cx: &mut App,
) -> bool {
    let weak = weak.clone();
    cx.update_window(handle, move |_, _, cx_w| {
        weak.upgrade()
            .map(|ws| ws.read(cx_w).has_no_projects())
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

/// True when the workspace referenced by `weak` already hosts a project
/// at `root`. Used by the `AddHere` policy path to keep the same-window
/// dedup intact under policy B (the cross-window dedup is intentionally
/// gone). Returns `false` if the entity is gone or the read fails — the
/// add path will run and the worst case is the workspace gracefully
/// rejects the redundant entry on its own.
fn workspace_has_root(
    handle: gpui::AnyWindowHandle,
    weak: &gpui::WeakEntity<crate::workspace::Workspace>,
    root: &std::path::Path,
    cx: &mut App,
) -> bool {
    let weak = weak.clone();
    let root = root.to_path_buf();
    cx.update_window(handle, move |_, _, cx_w| {
        weak.upgrade()
            .map(|ws| ws.read(cx_w).has_project_root(&root))
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

/// AddHere path — drive [`Workspace::add_project`] inside the active
/// window's render cycle. `Workspace::add_project` triggers
/// `persist_state` via `mutate_durable`, which writes the new project
/// file and updates the recent list in one shot, so no explicit
/// `touch_recent_in` is needed here.
fn add_path_to_workspace(
    handle: gpui::AnyWindowHandle,
    weak: &gpui::WeakEntity<crate::workspace::Workspace>,
    path: std::path::PathBuf,
    cx: &mut App,
) {
    // The handle captured by `handle_picked_folder` can go stale by the
    // time the chooser modal's submit callback fires — GPUI considers
    // the window "not found" inside `update_window` even though the
    // workspace itself is still alive (the modal entity's lifecycle
    // appears to invalidate the cached handle as part of close_dialog).
    // Probe first, then fall back to whichever workspace window the
    // registry currently considers active. The weak entity stays the
    // authoritative pointer; only the handle is re-resolved.
    let target_handle = match cx.update_window(handle, |_, _, _| {}) {
        Ok(()) => handle,
        Err(_) => match WindowRegistry::active_workspace(cx) {
            Some((fresh, _)) => {
                LogWriter::log(
                    ErrorReport::new(
                        "trace.add_project_flow: handle re-resolved via active_workspace",
                    )
                    .severity(ErrorSeverity::Info)
                    .at(file!(), line!())
                    .dedup("trace.add_project_flow.handle_refresh")
                    .build(),
                );
                fresh
            }
            None => {
                LogWriter::log(
                    ErrorReport::new("trace.add_project_flow: no active workspace to receive add")
                        .severity(ErrorSeverity::Warning)
                        .at(file!(), line!())
                        .dedup("trace.add_project_flow.no_target")
                        .build(),
                );
                return;
            }
        },
    };
    let weak = weak.clone();
    let update_result = cx.update_window(target_handle, move |_, window, cx_w| {
        if let Some(ws) = weak.upgrade() {
            ws.update(cx_w, |ws, cx| {
                ws.add_project(path, window, cx);
            });
        } else {
            LogWriter::log(
                ErrorReport::new("trace.add_project_flow: weak.upgrade=None (workspace dropped)")
                    .severity(ErrorSeverity::Warning)
                    .at(file!(), line!())
                    .dedup("trace.add_project_flow.weak_dropped")
                    .build(),
            );
        }
        crate::platform::desktop::activate(window);
    });
    if let Err(e) = &update_result {
        LogWriter::log(
            ErrorReport::new("trace.add_project_flow: update_window failed")
                .severity(ErrorSeverity::Warning)
                .at(file!(), line!())
                .with_context("error", format!("{e:?}"))
                .dedup("trace.add_project_flow.update_window_err")
                .build(),
        );
    }
    // SILENT-OK: failure was logged above; this discards the Result so the
    // outer fn doesn't have to thread one through the menus-refresh tail.
    let _ = update_result;
    crate::menus::refresh_recent_menu(cx);
}

/// NewWindow path — open a fresh workspace window seeded with `path`.
/// The new workspace's `persist_state` is responsible for writing the
/// initial workspace file and refreshing the recent list (via
/// `touch_recent_in`); we don't pre-write either here.
fn open_new_workspace_for_path(
    config: std::sync::Arc<daruda_config::Config>,
    path: &std::path::Path,
    cx: &mut App,
) {
    let project = daruda_store::project::Project::from_path(path);
    let opts = build_window_options(&config);
    open_workspace_window(config.clone(), None, Some(project), opts, cx);
    crate::menus::refresh_recent_menu(cx);
}

/// Ask path — open the [`OpenProjectModal`] in the active window and
/// route the user's choice through `add_path_to_workspace` or
/// `open_new_workspace_for_path`. "Don't ask again" persists the picked
/// choice into the workspace's [`WindowOpenPolicy`].
fn open_chooser_modal(
    config: std::sync::Arc<daruda_config::Config>,
    handle: gpui::AnyWindowHandle,
    weak: gpui::WeakEntity<crate::workspace::Workspace>,
    path: std::path::PathBuf,
    cx: &mut App,
) {
    let weak_for_modal = weak.clone();
    // `handle` is consumed by `try_update_workspace_window` below; the inner
    // modal callback re-enters the workspace via its own live `&mut Window`
    // instead (matches zed's `update_in` pattern — see `packages/app/src/AGENTS.md` G9).
    try_update_workspace_window(handle, cx, "open_chooser_modal", move |window, cx_w| {
        let config = config.clone();
        crate::workspace::open_project_modal::open_choose_window_modal(
            path,
            crate::workspace::open_project_modal::OpenProjectChoice::AddHere,
            move |choice, dont_ask, picked_path, window, app_cx| {
                if dont_ask && let Some(ws) = weak_for_modal.upgrade() {
                    ws.update(app_cx, |ws, cx| {
                        ws.set_window_open_policy(choice.as_policy(), cx);
                    });
                }
                match choice {
                    crate::workspace::open_project_modal::OpenProjectChoice::AddHere => {
                        // The modal callback already runs inside the
                        // workspace window's context (OpenProjectModal::submit
                        // re-enters via `cx.defer` + `update_window` on the
                        // workspace handle). Calling `add_path_to_workspace`
                        // here would re-enter `update_window` a second time
                        // on the same window — GPUI flags that as "window
                        // not found". Use the live `window` + `weak entity`
                        // directly (matches zed's `update_in` pattern).
                        if let Some(ws) = weak_for_modal.upgrade() {
                            ws.update(app_cx, |ws, cx| {
                                ws.add_project(picked_path.clone(), window, cx);
                            });
                            crate::platform::desktop::activate(window);
                        }
                        crate::menus::refresh_recent_menu(app_cx);
                    }
                    crate::workspace::open_project_modal::OpenProjectChoice::NewWindow => {
                        open_new_workspace_for_path(config.clone(), &picked_path, app_cx);
                    }
                }
            },
            window,
            cx_w,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn picked_folder_without_a_workspace_opens_a_window_for_it(cx: &mut TestAppContext) {
        crate::test_support::init_gpui_component(cx);
        let config = std::sync::Arc::new(daruda_config::Config::default());
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_path_buf();
        cx.update(|cx| handle_picked_folder(config, path.clone(), cx));
        cx.run_until_parked();
        let windows = cx.update(|cx| cx.windows());
        assert_eq!(windows.len(), 1);
        let has_root = cx.update(|cx| {
            WindowRegistry::workspace_for_window(windows[0], cx)
                .and_then(|ws| ws.upgrade())
                .is_some_and(|ws| ws.read(cx).has_project_root(&path))
        });
        assert!(has_root, "the new window hosts the picked folder");
    }
}
