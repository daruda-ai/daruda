use super::*;
use daruda_store::project::WorkspaceUuid;

fn pane(n: u64) -> PaneRef {
    PaneRef {
        workspace: WorkspaceUuid::default(),
        pane: n,
    }
}

#[test]
fn opaque_ids_preserve_slack_precision_and_discord_snowflakes() {
    let mut core = RoutingCore::<String>::default();
    let slack = "1700000000.000001".to_owned();
    let discord = "18446744073709551615".to_owned();
    core.record_sent(slack.clone(), pane(1));
    core.record_sent(discord.clone(), pane(2));
    let first = core.route_text("reply".into(), Some(slack), None).ready();
    let second = core.route_text("reply".into(), Some(discord), None).ready();
    assert!(matches!(
        first,
        InboundAction::InjectPrompt {
            pane: PaneRef { pane: 1, .. },
            ..
        }
    ));
    assert!(matches!(
        second,
        InboundAction::InjectPrompt {
            pane: PaneRef { pane: 2, .. },
            ..
        }
    ));
}

fn injected_into(core: &mut RoutingCore<String>) -> Option<PaneRef> {
    match core.route_text("carry on".into(), None, None).ready() {
        InboundAction::InjectPrompt { pane, .. } => Some(pane),
        _ => None,
    }
}

/// A pane chosen with `/use` keeps plain text only until another pane speaks:
/// the user is answering whoever spoke last.
#[test]
fn a_pane_that_speaks_after_the_selection_gets_the_plain_text() {
    let mut core = RoutingCore::<String>::default();
    core.command_state_mut().select(Some(pane(1)));
    core.record_sent("m1".into(), pane(2));
    assert_eq!(injected_into(&mut core), Some(pane(2)));
}

/// The orchestrator reporting on a chat it opened must not pull the phone
/// back to itself; the announced chat stays the target.
#[test]
fn a_bystander_ping_leaves_the_target_alone() {
    let mut core = RoutingCore::<String>::default();
    core.command_state_mut().select(Some(pane(1)));
    core.record_sent("announce".into(), pane(1));
    core.record_bystander_sent("report".into(), pane(9));
    assert_eq!(injected_into(&mut core), Some(pane(1)));
    // Still answerable by replying to it.
    let replied = core
        .route_text("ok".into(), Some("report".into()), None)
        .ready();
    assert!(matches!(
        replied,
        InboundAction::InjectPrompt {
            pane: PaneRef { pane: 9, .. },
            ..
        }
    ));
}

/// With nothing chosen and only a bystander heard from, plain text still has
/// somewhere to go rather than none.
#[test]
fn a_bystander_is_the_last_resort() {
    let mut core = RoutingCore::<String>::default();
    core.record_bystander_sent("report".into(), pane(9));
    assert_eq!(injected_into(&mut core), Some(pane(9)));
}

#[test]
fn only_the_orchestrators_ping_is_a_bystander() {
    let mut core = RoutingCore::<String>::default();
    let orchestrator = Some(pane(9));
    core.record_delivered("worker".into(), pane(1), orchestrator);
    core.record_delivered("report".into(), pane(9), orchestrator);
    assert_eq!(injected_into(&mut core), Some(pane(1)));
    core.record_delivered("worker2".into(), pane(2), orchestrator);
    assert_eq!(injected_into(&mut core), Some(pane(2)));
}

/// A pane that spoke and then closed hands plain text back to the pick, not
/// to itself through `last_pinged` — which would fail the same way forever.
#[test]
fn a_gone_pane_that_spoke_hands_plain_text_back_to_the_pick() {
    use crate::remote_channel::command::Absorbed;
    let mut core = RoutingCore::<String>::default();
    core.command_state_mut().select(Some(pane(2)));
    core.record_sent("m1".into(), pane(3));
    assert_eq!(core.forget(pane(3)), Absorbed::SelectionRestored);
    assert_eq!(injected_into(&mut core), Some(pane(2)));
    assert_eq!(core.command_state_mut().selected(), Some(pane(2)));
}

/// With no pick to fall back to, nothing is the target — not the gone pane.
#[test]
fn a_gone_pane_with_no_pick_leaves_plain_text_unaimed() {
    use crate::remote_channel::command::Absorbed;
    let mut core = RoutingCore::<String>::default();
    core.record_sent("m1".into(), pane(3));
    assert_eq!(core.forget(pane(3)), Absorbed::SelectionDropped);
    assert!(matches!(
        core.route_text("carry on".into(), None, None),
        Routed::NeedsTarget(_)
    ));
}

/// A gone pane the plain text was not going to changes nothing worth saying.
#[test]
fn forgetting_a_pane_plain_text_was_not_aimed_at_moves_nothing() {
    use crate::remote_channel::command::Absorbed;
    let mut core = RoutingCore::<String>::default();
    core.record_sent("m1".into(), pane(3));
    core.record_sent("m2".into(), pane(4));
    assert_eq!(core.forget(pane(3)), Absorbed::Nothing);
    assert_eq!(injected_into(&mut core), Some(pane(4)));
}

/// A reply to a question card answers it, slash or not: only a command daruda
/// owns outranks the card.
#[test]
fn only_an_owned_command_outranks_a_question_card_reply() {
    let mut core = RoutingCore::<String>::default();
    let question = super::super::QuestionPromptRef {
        session: 1,
        question_id: 4,
        field: 0,
    };
    let live = Some(QuestionCard::Live {
        pane: pane(1),
        question,
    });
    let reply = |core: &mut RoutingCore<String>, text: &str, card| {
        core.route_text(text.into(), Some("m".into()), card).ready()
    };
    assert!(matches!(
        reply(&mut core, "/list", live),
        InboundAction::RunCommand { .. }
    ));
    assert_eq!(
        reply(&mut core, "/usage", live),
        InboundAction::RespondQuestion {
            pane: pane(1),
            question,
            reply: QuestionReply::Text("/usage".into()),
        }
    );
    assert_eq!(
        reply(&mut core, "late", Some(QuestionCard::Settled)),
        InboundAction::StaleQuestion
    );
}

/// A reply inside one pane's thread goes to that pane and leaves the
/// plain-text target where it was, so the next top-level message is not
/// redirected by an answer given elsewhere.
#[test]
fn a_thread_reply_reaches_its_pane_without_moving_the_target() {
    let mut core = RoutingCore::<String>::default();
    core.record_sent("1.1".into(), pane(1));
    assert!(matches!(
        core.route_text_to("go".into(), pane(2), None).ready(),
        InboundAction::InjectPrompt {
            pane: PaneRef { pane: 2, .. },
            ..
        }
    ));
    assert_eq!(injected_into(&mut core), Some(pane(1)));
}

/// How each kind of text is classified before any target is consulted. A
/// typo or a slash daruda does not own is never answered here: the agent's
/// slash namespace is open, so only the pane can say whether `/usage` is its
/// command or a typo of `/use`. With nothing to aim at, the question is
/// handed on rather than dropped.
#[test]
fn text_is_classified_before_its_target_is_chosen() {
    use crate::control::spec::{ControlCommand, ParseError};
    let target = pane(10);
    let unknown_slash = |name: &str, text: &str, suggestion| InboundAction::UnknownSlash {
        pane: target,
        name: name.into(),
        text: text.into(),
        suggestion,
    };
    let cases: [(&str, Option<PaneRef>, Routed); 8] = [
        (
            "/list",
            None,
            Routed::Ready(InboundAction::RunCommand {
                command: ControlCommand::List,
            }),
        ),
        (
            "/lst",
            None,
            Routed::NeedsTarget(Unaimed::Slash {
                name: "lst".into(),
                text: "/lst".into(),
                suggestion: Some("list"),
            }),
        ),
        // An agent command must reach the agent, not a typo answer.
        (
            "/usage",
            Some(target),
            Routed::Ready(unknown_slash("usage", "/usage", Some("use"))),
        ),
        // With no target the reason is the missing target, not a typo.
        (
            "/usage",
            None,
            Routed::NeedsTarget(Unaimed::Slash {
                name: "usage".into(),
                text: "/usage".into(),
                suggestion: Some("use"),
            }),
        ),
        // A command daruda owns, used wrongly, stays daruda's to answer.
        (
            "/say",
            Some(target),
            Routed::Ready(InboundAction::ReportParseError {
                error: ParseError::MissingArgument { command: "say" },
            }),
        ),
        (
            "hello",
            None,
            Routed::NeedsTarget(Unaimed::Text {
                text: "hello".into(),
            }),
        ),
        (
            "add tests too",
            Some(target),
            Routed::Ready(InboundAction::InjectPrompt {
                pane: target,
                text: "add tests too".into(),
            }),
        ),
        // The selection does not outrank an owned command.
        (
            "/list",
            Some(target),
            Routed::Ready(InboundAction::RunCommand {
                command: ControlCommand::List,
            }),
        ),
    ];
    for (text, selected, expected) in cases {
        let mut core = RoutingCore::<String>::default();
        core.command_state_mut().select(selected);
        assert_eq!(
            core.route_text(text.into(), None, None),
            expected,
            "{text} with selection {selected:?}"
        );
    }
}

/// A reply to a recorded ping goes to that ping's pane even when another
/// pane spoke since; a reply to a message no longer recorded falls back to
/// the pane that spoke last.
#[test]
fn a_reply_reaches_its_pings_pane_or_falls_back_to_the_last_one() {
    let mut core = RoutingCore::<String>::default();
    core.record_sent("41".into(), pane(10));
    core.record_sent("50".into(), pane(99));
    for (reply_to, expected) in [("41", pane(10)), ("999", pane(99))] {
        assert_eq!(
            core.route_text("answer".into(), Some(reply_to.into()), None)
                .ready(),
            InboundAction::InjectPrompt {
                pane: expected,
                text: "answer".into(),
            },
            "reply to {reply_to}"
        );
    }
}

/// The reply table is bounded: past the cap the oldest messages are
/// forgotten, and a reply to one of them falls back to the last pinged pane.
#[test]
fn the_reply_table_evicts_its_oldest_messages() {
    let mut core = RoutingCore::<String>::default();
    let extra = 5;
    for i in 0..(SENT_PINGS_CAP + extra) as u64 {
        core.record_sent(i.to_string(), pane(i));
    }
    assert_eq!(core.sent_pings.len(), SENT_PINGS_CAP);
    assert_eq!(core.sent_pings_order.len(), SENT_PINGS_CAP);
    let newest = (SENT_PINGS_CAP + extra - 1) as u64;
    let oldest_kept = extra as u64;
    for (reply_to, expected) in [(0, newest), (oldest_kept, oldest_kept)] {
        assert_eq!(
            core.route_text("late reply".into(), Some(reply_to.to_string()), None)
                .ready(),
            InboundAction::InjectPrompt {
                pane: pane(expected),
                text: "late reply".into(),
            },
            "reply to {reply_to}"
        );
    }
}

/// A listing button selects its row's pane, and keeps doing so when tapped
/// again; a token from no listing answers as stale.
#[test]
fn a_listing_tap_selects_its_row_until_the_listing_is_superseded() {
    use crate::control::spec::Ordinal;
    let mut core = RoutingCore::<String>::default();
    let target = pane(10);
    core.command_state_mut()
        .record_listing(&crate::remote_channel::command::tests::listing_of(&[
            target,
        ]));
    let token = core
        .command_state_mut()
        .listing_token(Ordinal(1))
        .expect("a token for the first row");
    for _ in 0..2 {
        assert_eq!(
            core.route_listing(&token),
            InboundAction::SelectTarget { pane: target }
        );
    }
    assert_eq!(core.route_listing("l:unknown"), InboundAction::StaleListing);
}
