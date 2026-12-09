use crate::workspace::{
    pages::{
        Page,
        flows::execution_fixture::{ExecutionShot, seed},
    },
    tests::build_workspace_with,
};
use gpui::TestAppContext;

#[gpui::test]
fn execution_cards_paint_after_the_initial_bounds_notification(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let dir = seed(root.path(), ExecutionShot::Retry);
    let project = daruda_store::project::Project::from_path(root.path());
    let (window, workspace) =
        build_workspace_with(cx, &daruda_config::Config::default(), Some(project));
    let mut vcx = gpui::VisualTestContext::from_window(window.into(), cx);
    super::super::CARDS_DRAWN.with(|n| n.set(0));
    workspace.update_in(&mut vcx, |ws, window, cx| {
        ws.open_page(Page::Flows, window, cx);
        ws.open_run_detail(ws.active, &dir, window, cx);
    });
    vcx.run_until_parked();
    assert!(
        super::super::CARDS_DRAWN.with(|n| n.get()) >= 2,
        "initial bounds must trigger a second paint of execution cards"
    );
    super::super::CARDS_DRAWN.with(|n| n.set(0));
    workspace.update_in(&mut vcx, |_, window, _| window.refresh());
    vcx.run_until_parked();
    assert!(
        super::super::CARDS_DRAWN.with(|n| n.get()) >= 2,
        "global invalidation must retain the measured graph cards"
    );
}
#[gpui::test]
fn background_drag_and_scroll_move_the_execution_canvas(cx: &mut TestAppContext) {
    use crate::workspace::pages::flows::detail::FlowDetailBody;
    use gpui::{MouseButton, ScrollDelta, ScrollEvent, TouchPhase, point, px};
    let root = tempfile::tempdir().unwrap();
    let dir = seed(root.path(), ExecutionShot::Completed);
    let project = daruda_store::project::Project::from_path(root.path());
    let (window, workspace) =
        build_workspace_with(cx, &daruda_config::Config::default(), Some(project));
    let mut vcx = gpui::VisualTestContext::from_window(window.into(), cx);
    workspace.update_in(&mut vcx, |ws, window, cx| {
        ws.open_page(Page::Flows, window, cx);
        ws.open_run_detail(ws.active, &dir, window, cx);
    });
    vcx.run_until_parked();
    let canvas = workspace.read_with(&vcx, |ws, _| {
        let FlowDetailBody::Run(run) = &ws.pages.flows.detail.as_ref().unwrap().body else {
            panic!("run");
        };
        run.execution.graph.view().unwrap().canvas.clone()
    });
    let (bounds, offset, zoom) = canvas.read_with(&vcx, |canvas, _| {
        (
            canvas.viewport().window_bounds().unwrap(),
            canvas.viewport().offset(),
            canvas.viewport().zoom(),
        )
    });
    let start = bounds.origin + point(px(10.0), px(10.0));
    let delta = point(px(35.0), px(23.0));
    vcx.simulate_mouse_move(start, None, Default::default());
    vcx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    vcx.simulate_mouse_move(start + delta, Some(MouseButton::Left), Default::default());
    vcx.simulate_mouse_up(start + delta, MouseButton::Left, Default::default());
    vcx.run_until_parked();
    canvas.read_with(&vcx, |canvas, _| {
        assert_eq!(canvas.viewport().offset(), offset + delta);
        assert_eq!(canvas.viewport().zoom(), zoom);
    });
    vcx.simulate_event(ScrollEvent {
        source: gpui::ScrollSource::Pointer,
        position: start,
        delta: ScrollDelta::Pixels(delta),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    vcx.run_until_parked();
    canvas.read_with(&vcx, |canvas, _| {
        assert_eq!(canvas.viewport().offset(), offset + delta + delta);
        assert_eq!(canvas.viewport().zoom(), zoom);
    });
    let lines = point(2.0, -3.0);
    vcx.simulate_event(ScrollEvent {
        source: gpui::ScrollSource::Pointer,
        position: start,
        delta: ScrollDelta::Lines(lines),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
    vcx.run_until_parked();
    canvas.read_with(&vcx, |canvas, _| {
        assert_eq!(
            canvas.viewport().offset(),
            offset + delta + delta + point(px(48.0), px(-72.0))
        );
        assert_eq!(canvas.viewport().zoom(), zoom);
    });
    vcx.simulate_event(ScrollEvent {
        source: gpui::ScrollSource::Pointer,
        position: start,
        delta: ScrollDelta::Pixels(delta),
        modifiers: gpui::Modifiers {
            control: true,
            ..Default::default()
        },
        touch_phase: TouchPhase::Moved,
    });
    vcx.run_until_parked();
    canvas.read_with(&vcx, |canvas, _| assert!(canvas.viewport().zoom() < zoom));
}
