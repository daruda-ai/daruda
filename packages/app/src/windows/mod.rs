//! Window lifecycle — open / close / replace workspace windows.
//!
//! `open_guard` holds the re-entrancy guard around the project-opening
//! flows (`folder`, `recent`) so the async folder picker cannot race with
//! itself or sweep a window that another in-flight open just spawned.

mod close;
mod folder;
mod open;
mod open_guard;
mod options;
mod recent;

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;
use gpui::{App, prelude::*};

pub(crate) use close::close_all_workspace_windows;
pub(crate) use folder::{
    open_requested_directory, prompt_and_open_folder, prompt_and_open_folder_with_policy,
};
pub(crate) use open::{
    OpenMode, open_empty_workspace_window, open_project_with_mode, open_settings_in_some_workspace,
    open_workspace_window, try_open_workspace_window,
};
pub(crate) use options::build_window_options;
pub(crate) use recent::{open_recent_idx, open_recent_uuid, report_restore_failure};

/// Enter `handle`'s window context to run `f`. Failures route through
/// the on-disk log (Layer 3) with `site` as the dedup tag, so the
/// May-2026 silent-failure class — `let _ = cx.update_window(...)`
/// swallowing a "window not found" inside a modal callback — can no
/// longer hide. Every new caller that needs to re-enter a window from
/// outside its event loop must go through this helper or a
/// `match`/`?` of its own; `scripts/lint-no-silent-update.sh` enforces.
pub(crate) fn try_update_workspace_window<F>(
    handle: gpui::AnyWindowHandle,
    cx: &mut App,
    site: &'static str,
    f: F,
) where
    F: FnOnce(&mut gpui::Window, &mut App),
{
    match cx.update_window(handle, move |_, window, cx_w| f(window, cx_w)) {
        Ok(()) => {}
        Err(e) => {
            LogWriter::log(
                ErrorReport::new("Failed to enter window context")
                    .severity(ErrorSeverity::Warning)
                    .at(file!(), line!())
                    .with_context("site", site)
                    .with_context("error", format!("{e}"))
                    .dedup(format!("window.update_failed.{site}"))
                    .build(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn update_runs_on_a_live_window_and_skips_a_closed_one(cx: &mut TestAppContext) {
        crate::test_support::init_gpui_component(cx);
        let config = std::sync::Arc::new(daruda_config::Config::default());
        let handle = cx.update(|cx| {
            let opts = build_window_options(&config);
            try_open_workspace_window(config.clone(), None, None, opts, cx).unwrap()
        });
        let ran = std::rc::Rc::new(std::cell::Cell::new(0));
        let enter = |cx: &mut TestAppContext| {
            let ran = ran.clone();
            cx.update(|cx| {
                try_update_workspace_window(handle, cx, "test.live", move |_, _| {
                    ran.set(ran.get() + 1);
                });
            });
        };
        enter(cx);
        assert_eq!(ran.get(), 1);
        cx.update(close_all_workspace_windows);
        cx.run_until_parked();
        enter(cx);
        assert_eq!(ran.get(), 1, "a closed window is logged, not entered");
    }
}
