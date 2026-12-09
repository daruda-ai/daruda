//! Closing every workspace window at once.

use gpui::{App, prelude::*};

use crate::window_registry::WindowRegistry;

/// Close every currently-open Workspace window. Runs on the next
/// tick so callers can trigger this from a menu dispatch without
/// re-entering the current update cycle.
///
/// `drain_handles` atomically clears the registry before the async
/// close fires, so a double-trigger (e.g. two rapid CloseProject
/// dispatches) returns an empty list on the second call and exits
/// immediately without sweeping windows the first call already queued.
pub(crate) fn close_all_workspace_windows(cx: &mut App) {
    let targets = WindowRegistry::drain_handles(cx);
    if targets.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        // SILENT-OK: window or process may exit during async picker / close-loop / registry iteration
        cx.update(|cx| {
            for handle in targets {
                // SILENT-OK: window or process may exit during async picker / close-loop / registry iteration
                let _ = cx.update_window(handle, |_, window, _| {
                    window.remove_window();
                });
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn closes_every_registered_workspace_window(cx: &mut TestAppContext) {
        crate::test_support::init_gpui_component(cx);
        let config = std::sync::Arc::new(daruda_config::Config::default());
        for _ in 0..2 {
            cx.update(|cx| {
                let opts = super::super::build_window_options(&config);
                super::super::try_open_workspace_window(config.clone(), None, None, opts, cx)
                    .unwrap();
            });
        }
        cx.update(|cx| {
            close_all_workspace_windows(cx);
            // The registry is already drained, so a second trigger is a no-op.
            close_all_workspace_windows(cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows()).is_empty());
    }
}
