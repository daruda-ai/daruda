use super::*;
use gpui::TestAppContext;

use crate::workspace::Workspace;

fn test_data_dir() -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("daruda_wr_test_{id}"))
}

#[test]
fn default_registry_is_empty() {
    let registry = WindowRegistry::default();
    assert!(registry.workspaces.is_empty());
}

#[gpui::test]
fn all_handles_returns_empty_without_global(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert!(WindowRegistry::all_handles(cx).is_empty());
    });
}

#[gpui::test]
fn for_each_workspace_noop_when_empty(cx: &mut TestAppContext) {
    let mut visited = 0usize;
    cx.update(|cx| {
        WindowRegistry::for_each_workspace(cx, |_, _, _| {
            visited += 1;
        });
    });
    assert_eq!(visited, 0);
}

/// What [`make_window`] hands back: the window and the `Workspace` inside
/// it, both of which a test has to keep alive for the registry entry to
/// stay upgradable.
type TestWindow = (
    gpui::WindowHandle<gpui_component::Root>,
    gpui::Entity<Workspace>,
);

/// Construct the same `Root`-wrapped Workspace shape used in production,
/// joined to the registry the way production joins it. The test
/// constructor keeps the watchers, PTY and polling out of these tests.
fn make_window(cx: &mut TestAppContext, config: &daruda_config::Config) -> TestWindow {
    crate::test_support::init_gpui_component(cx);
    let workspace_for_root = std::cell::RefCell::new(None);
    let wh = cx.add_window(|window, cx| {
        let workspace = cx.new(|cx| {
            let ws =
                Workspace::new_with_project_for_test(config, None, test_data_dir(), window, cx);
            Workspace::join_window_registry(window, cx);
            ws
        });
        *workspace_for_root.borrow_mut() = Some(workspace.clone());
        gpui_component::Root::new(workspace, window, cx)
    });
    let workspace = workspace_for_root.borrow().clone().unwrap();
    (wh, workspace)
}

#[gpui::test]
fn single_workspace_registers_and_appears_in_all_handles(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let (_wh, _ws) = make_window(cx, &config);

    cx.update(|cx| {
        assert_eq!(WindowRegistry::all_handles(cx).len(), 1);
    });
}

#[gpui::test]
fn two_workspaces_both_appear_in_all_handles(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let (_wh1, _ws1) = make_window(cx, &config);
    let (_wh2, _ws2) = make_window(cx, &config);

    cx.update(|cx| {
        assert_eq!(WindowRegistry::all_handles(cx).len(), 2);
    });
}

#[gpui::test]
fn for_each_workspace_visits_all_registered(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let (_wh1, _ws1) = make_window(cx, &config);
    let (_wh2, _ws2) = make_window(cx, &config);

    let mut visited = 0usize;
    cx.update(|cx| {
        WindowRegistry::for_each_workspace(cx, |_, _, _| {
            visited += 1;
        });
    });
    assert_eq!(visited, 2);
}

#[gpui::test]
fn deregister_removes_entry(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let (_wh, workspace) = make_window(cx, &config);

    cx.update(|cx| {
        assert_eq!(WindowRegistry::all_handles(cx).len(), 1);
        let weak = workspace.downgrade();
        WindowRegistry::deregister(&weak, cx);
        assert_eq!(WindowRegistry::all_handles(cx).len(), 0);
    });
}

#[gpui::test]
fn drain_handles_clears_registry(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let (_wh1, _ws1) = make_window(cx, &config);
    let (_wh2, _ws2) = make_window(cx, &config);

    cx.update(|cx| {
        let drained = WindowRegistry::drain_handles(cx);
        assert_eq!(drained.len(), 2);
        assert!(WindowRegistry::all_handles(cx).is_empty());
    });
}

/// Two workspaces, one hosting the orchestrator. Both stay live for the caller.
fn register_user_and_orchestrator(cx: &mut TestAppContext) -> (TestWindow, TestWindow) {
    // `make_window` joins the registry the way production does, so only
    // the host registration below is explicit here.
    let config = daruda_config::Config::default();
    let user = make_window(cx, &config);
    let orch = make_window(cx, &config);
    cx.update(|cx| {
        WindowRegistry::register_orchestrator(orch.0.into(), orch.1.downgrade(), cx);
    });
    (user, orch)
}

#[gpui::test]
fn drain_handles_includes_the_orchestrator(cx: &mut TestAppContext) {
    let (_user, _orch) = register_user_and_orchestrator(cx);
    cx.update(|cx| {
        assert_eq!(
            WindowRegistry::drain_handles(cx).len(),
            2,
            "close-all must actually close it"
        );
        assert!(
            WindowRegistry::orchestrator(cx).is_none(),
            "drain clears the slot"
        );
    });
}

/// Hosting a session must neither remove nor duplicate the workspace.
#[gpui::test]
fn registering_the_orchestrator_preserves_the_workspace_list(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let (handle, ws) = make_window(cx, &config);
    cx.update(|cx| {
        assert_eq!(WindowRegistry::all_handles(cx).len(), 1);
        WindowRegistry::register_orchestrator(handle.into(), ws.downgrade(), cx);
        assert_eq!(WindowRegistry::all_handles(cx).len(), 1);
        let mut seen = 0usize;
        WindowRegistry::for_each_workspace(cx, |_, _, _| seen += 1);
        assert_eq!(seen, 1, "walked once, not twice");
    });
}

/// A replaced orchestrator's window is closed *after* the replacement took
/// the slot, so its release hook must not evict the live one.
#[gpui::test]
fn a_released_predecessor_does_not_evict_its_replacement(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let first = make_window(cx, &config);
    let second = make_window(cx, &config);
    cx.update(|cx| {
        WindowRegistry::register_orchestrator(first.0.into(), first.1.downgrade(), cx);
        WindowRegistry::register_orchestrator(second.0.into(), second.1.downgrade(), cx);
        // The predecessor's hook fires now, naming itself.
        WindowRegistry::clear_orchestrator_if(&first.1.downgrade(), cx);
        let held = WindowRegistry::orchestrator(cx).expect("replacement still held");
        assert_eq!(held.1, second.1.downgrade());

        WindowRegistry::clear_orchestrator_if(&second.1.downgrade(), cx);
        assert!(WindowRegistry::orchestrator(cx).is_none());
    });
}

#[gpui::test]
fn only_one_orchestrator_is_held(cx: &mut TestAppContext) {
    let (_user, _orch) = register_user_and_orchestrator(cx);
    let config = daruda_config::Config::default();
    let second = make_window(cx, &config);
    cx.update(|cx| {
        WindowRegistry::register_orchestrator(second.0.into(), second.1.downgrade(), cx);
        let mut seen = 0usize;
        WindowRegistry::for_each_workspace(cx, |_, _, _| seen += 1);
        assert_eq!(
            seen, 3,
            "replacing the host does not remove either workspace"
        );
    });
}

#[gpui::test]
fn orchestrator_host_remains_an_active_workspace(cx: &mut TestAppContext) {
    let (_, host) = register_user_and_orchestrator(cx);
    cx.update_window(host.0.into(), |_, window, _| window.activate_window())
        .unwrap();
    cx.update(|cx| {
        assert_eq!(
            WindowRegistry::active_workspace(cx).unwrap().0,
            host.0.into()
        );
    });
}

#[gpui::test]
fn clearing_the_orchestrator_leaves_the_user_list_alone(cx: &mut TestAppContext) {
    let (_user, _orch) = register_user_and_orchestrator(cx);
    cx.update(|cx| {
        WindowRegistry::clear_orchestrator(cx);
        assert!(WindowRegistry::orchestrator(cx).is_none());
        assert_eq!(WindowRegistry::all_handles(cx).len(), 2);
    });
}

#[gpui::test]
fn double_deregister_is_idempotent(cx: &mut TestAppContext) {
    let config = daruda_config::Config::default();
    let (_wh, workspace) = make_window(cx, &config);

    cx.update(|cx| {
        let weak = workspace.downgrade();
        WindowRegistry::deregister(&weak, cx);
        WindowRegistry::deregister(&weak, cx);
        assert!(WindowRegistry::all_handles(cx).is_empty());
    });
}
