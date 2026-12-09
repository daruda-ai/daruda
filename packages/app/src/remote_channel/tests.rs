use super::*;
use futures::{FutureExt as _, StreamExt as _};

fn flow_question(ask_id: u64) -> bridge::FlowAskPrompt {
    bridge::FlowAskPrompt {
        worktree: "/worktree".into(),
        run_dir: "/worktree/.daruda/flow-runs/run".into(),
        ask_id,
        summary: "Choose an option".into(),
        buttons: vec![(
            "Keep once".into(),
            bridge::PermissionDecision::Allow("original-once".into()),
        )],
    }
}

#[gpui::test]
fn flow_question_fanout_attempts_every_eligible_channel(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let mut remote = global::tests::setup(cx);
        global::test_support::add_telegram(cx);
        for (index, (delivery, expected)) in [
            (
                global::Delivery::Explicit,
                &["personal", "telegram", "work"][..],
            ),
            (
                global::Delivery::Presence { away: false },
                &["personal"][..],
            ),
            (
                global::Delivery::Presence { away: true },
                &["personal", "telegram", "work"][..],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let prompt = flow_question(index as u64);
            assert!(send_flow_ask(prompt.clone(), delivery, cx));
            let mut channels = Vec::new();
            while let Some(Some(pending)) = remote.next().now_or_never() {
                let bridge::Outbound::FlowAsk(queued) = pending.outbound else {
                    panic!("flow question");
                };
                assert_eq!(queued.ask_id, prompt.ask_id);
                assert_eq!(queued.buttons, prompt.buttons);
                channels.push(pending.id);
            }
            channels.sort();
            assert_eq!(channels, expected, "{delivery:?}");
        }
        drop(remote);
        assert!(!send_flow_ask(
            flow_question(3),
            global::Delivery::Explicit,
            cx
        ));
    });
}

#[gpui::test]
fn card_completion_only_edits_a_settled_receipt(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let mut edits = Vec::new();
        let card = cards::CardId::FlowAsk {
            run_dir: "/worktree/.daruda/flow-runs/run".into(),
            ask_id: 1,
        };
        for completion in [
            cards::CardCompletion::Ignored,
            cards::CardCompletion::Unconfirmed,
            cards::CardCompletion::Delivered,
            cards::CardCompletion::Edit {
                receipt: "message",
                label: "Allowed".into(),
            },
        ] {
            apply_card_completion(
                &card,
                completion,
                |receipt, label, _| edits.push((receipt, label)),
                cx,
            );
        }
        assert_eq!(edits, vec![("message", "Allowed".to_string())]);
    });
}
