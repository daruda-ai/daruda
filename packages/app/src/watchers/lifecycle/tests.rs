use super::*;
use crate::control::approval::{self, ApprovalOutcome};
use crate::platform::presence::AwaySignal;
use crate::remote_channel::global::Delivery;
use std::time::{Duration, Instant};

fn away(cx: &mut App) {
    crate::app_presence::seed_for_test(
        AwaySignal::HERE.observe(
            false,
            Some(Duration::from_secs(300)),
            Instant::now() - Duration::from_secs(120),
        ),
        false,
        Some(Duration::from_secs(300)),
        cx,
    );
}

#[gpui::test]
fn the_presence_pump_relays_waiting_approvals_without_a_workspace(cx: &mut gpui::TestAppContext) {
    let (mut remote, id) = cx.update(|cx| {
        let remote = crate::remote_channel::global::tests::setup(cx);
        crate::remote_channel::global::test_support::add_telegram(cx);
        let (id, _) = approval::request(
            "Create worktree".into(),
            Delivery::Presence { away: false },
            cx,
        );
        away(cx);
        spawn_presence_and_phone_pump(cx);
        (remote, id)
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(15));
    cx.run_until_parked();
    let mut channels = Vec::new();
    while let Ok(pending) = remote.try_recv() {
        channels.push(pending.id);
    }
    channels.sort();
    assert_eq!(channels, ["personal", "telegram", "work"]);
    cx.executor().advance_clock(Duration::from_secs(15));
    cx.run_until_parked();
    assert!(remote.try_recv().is_err());
    cx.update(|cx| assert!(approval::withdraw(id, cx)));
}

#[gpui::test]
fn the_presence_pump_does_not_relay_a_cancelled_approval(cx: &mut gpui::TestAppContext) {
    let (mut remote, answer) = cx.update(|cx| {
        let mut remote = crate::remote_channel::global::tests::setup(cx);
        crate::remote_channel::global::test_support::add_telegram(cx);
        let (id, answer) = approval::request(
            "Create worktree".into(),
            Delivery::Presence { away: false },
            cx,
        );
        assert_eq!(remote.try_recv().unwrap().id, "personal");
        assert!(approval::withdraw(id, cx));
        away(cx);
        spawn_presence_and_phone_pump(cx);
        (remote, answer)
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(15));
    cx.run_until_parked();
    assert_eq!(answer.try_recv(), Ok(ApprovalOutcome::Withdrawn));
    assert!(remote.try_recv().is_err());
}

#[gpui::test]
fn an_away_relay_near_expiry_leaves_two_minutes_to_answer(cx: &mut gpui::TestAppContext) {
    let (mut remote, id, answer) = cx.update(|cx| {
        let mut remote = crate::remote_channel::global::tests::setup(cx);
        crate::remote_channel::global::test_support::add_telegram(cx);
        let (id, answer) = approval::request(
            "Create worktree".into(),
            Delivery::Presence { away: false },
            cx,
        );
        assert_eq!(remote.try_recv().unwrap().id, "personal");
        (remote, id, answer)
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(284));
    cx.update(|cx| {
        away(cx);
        spawn_presence_and_phone_pump(cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(15));
    cx.run_until_parked();
    let mut relayed = [remote.try_recv().unwrap().id, remote.try_recv().unwrap().id];
    relayed.sort();
    assert_eq!(relayed, ["telegram", "work"]);
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(answer.is_empty());
    cx.executor().advance_clock(Duration::from_secs(117));
    cx.run_until_parked();
    cx.update(|cx| assert!(approval::is_waiting(id, cx)));
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(answer.try_recv(), Ok(ApprovalOutcome::TimedOut));
}
