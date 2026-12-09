use super::*;
use gpui::{AppContext as _, TestAppContext};

fn pane(n: u64) -> PaneRef {
    PaneRef {
        workspace: daruda_store::project::WorkspaceUuid::new(),
        pane: n,
    }
}

#[test]
fn the_orchestrator_cannot_target_itself() {
    let own = pane(1);
    assert_eq!(
        guard_self_target(own, Some(own)),
        Err(ControlError::SelfTargetRefused)
    );
}

#[test]
fn a_non_self_target_passes() {
    let own = pane(1);
    let other = PaneRef {
        workspace: own.workspace,
        pane: own.pane + 1,
    };
    assert_eq!(guard_self_target(other, Some(own)), Ok(()));
    // Same pane number, another window: not the same pane.
    assert_eq!(guard_self_target(pane(own.pane), Some(own)), Ok(()));
}

/// With no orchestrator up, nothing is self — the guard must not refuse
/// every pane just because the comparison has no left-hand side.
#[test]
fn nothing_is_self_when_no_orchestrator_is_running() {
    assert_eq!(guard_self_target(pane(0), None), Ok(()));
}

#[gpui::test]
fn a_full_queue_refuses_another_prompt(cx: &mut TestAppContext) {
    let fixture = crate::test_support::workspace_with_agent_chat(cx);
    let target = fixture
        .workspace
        .read_with(cx, |ws, cx| ws.control_snapshot(cx)[0].1.target);

    cx.update(|cx| assert_eq!(guard_queue_depth(target, cx), Ok(())));

    fixture.workspace.update(cx, |ws, cx| {
        ws.fill_prompt_queue_for_test(target.pane.into(), QUEUE_DEPTH_MAX, cx)
    });
    cx.update(|cx| {
        assert_eq!(guard_queue_depth(target, cx), Err(ControlError::QueueFull));
    });
}

/// A pane the caller named wrongly is `TargetGone`'s business; this guard
/// has no opinion, or a bad handle would report the wrong reason.
#[gpui::test]
fn an_unknown_pane_is_not_this_guards_refusal(cx: &mut TestAppContext) {
    let _fixture = crate::test_support::workspace_with_agent_chat(cx);
    cx.update(|cx| assert_eq!(guard_queue_depth(pane(9_999), cx), Ok(())));
}

/// Lanes the user opened must not consume the agent's budget.
#[gpui::test]
fn the_budget_counts_only_agent_created_lanes(cx: &mut TestAppContext) {
    let fixture = crate::test_support::workspace_with_agent_chat(cx);
    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.workspace.update(cx, |ws, cx| {
            ws.open_agent_chat_panes_in_fresh_lanes_for_test(3, window, cx)
        });
    })
    .expect("window is live");

    cx.update(|cx| {
        assert_eq!(guard_agent_budget(cx), Ok(()));
        for _ in 0..AGENT_LANE_BUDGET {
            note_agent_created_lane(cx);
        }
        assert_eq!(spent_budget_for_test(cx), AGENT_LANE_BUDGET);
        assert_eq!(guard_agent_budget(cx), Err(ControlError::AgentLimitReached));
    });
}

/// The counter must not wrap back into an allowance.
#[gpui::test]
fn a_spent_budget_stays_spent(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for _ in 0..AGENT_LANE_BUDGET + 4 {
            note_agent_created_lane(cx);
        }
        assert_eq!(guard_agent_budget(cx), Err(ControlError::AgentLimitReached));
    });
}
