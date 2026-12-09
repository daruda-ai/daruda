use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use super::*;
use daruda_config::remote::{ChannelConfig, ChannelKind};

fn message(update_id: i64, chat_id: i64, text: &str) -> Update {
    Update {
        update_id,
        kind: UpdateKind::Message {
            chat_id,
            text: text.into(),
            reply_to_message_id: None,
        },
    }
}

fn unsupported(update_id: i64) -> Update {
    Update {
        update_id,
        kind: UpdateKind::Unsupported,
    }
}

/// When the stand-in foreground claims what the session hands over.
#[derive(Clone, Copy)]
enum Foreground {
    /// As it is handed over.
    AtOnce,
    /// On the session's next wait, as a claim landing a moment later does.
    OnWait,
    /// Never, as a foreground stuck on a slow command.
    Never,
}

/// What one scripted session did, in order.
#[derive(Default)]
struct Run {
    /// `fetch <offset> <timeout>` and `claim <id>` lines, as they happened.
    log: Vec<String>,
    handed: Vec<String>,
    /// The receipts of taps answered without being handed on.
    released: Vec<String>,
    ready: usize,
    slept: Duration,
    /// What ended the session, when not an interrupt.
    fault: Option<TransportError>,
}

/// Serve `script`'s `getUpdates` answers in turn, then stop. `verdict` is the
/// worker's answer for each update handed over; a queued one is claimed as
/// `foreground` says. `claimed` starts as the inbox's highest claim.
fn serve_script(
    claimed: Option<i64>,
    script: Vec<std::result::Result<Vec<Update>, ClientError>>,
    verdict: impl Fn(&Incoming) -> Delivered,
    foreground: Foreground,
) -> Run {
    let interrupt = AtomicBool::new(false);
    let claimed = Cell::new(claimed);
    let pending = RefCell::new(Vec::<i64>::new());
    let record = RefCell::new(Run::default());
    let claim = |id: i64| {
        claimed.set(Some(claimed.get().map_or(id, |max| max.max(id))));
        record.borrow_mut().log.push(format!("claim {id}"));
    };
    let mut script = VecDeque::from(script);
    let outcome = serve(
        &interrupt,
        || claimed.get(),
        |incoming| {
            let id: i64 = incoming.event_id.parse().unwrap();
            record.borrow_mut().handed.push(incoming.event_id.clone());
            let delivered = verdict(&incoming);
            if delivered == Delivered::Queued {
                match foreground {
                    Foreground::AtOnce => claim(id),
                    Foreground::OnWait => pending.borrow_mut().push(id),
                    Foreground::Never => {}
                }
            }
            delivered
        },
        || record.borrow_mut().ready += 1,
        |receipt| record.borrow_mut().released.push(receipt.to_owned()),
        |offset, timeout| {
            record
                .borrow_mut()
                .log
                .push(format!("fetch {offset} {timeout}"));
            script.pop_front().unwrap_or_else(|| {
                interrupt.store(true, Ordering::SeqCst);
                Ok(Vec::new())
            })
        },
        |duration| {
            record.borrow_mut().slept += duration;
            for id in pending.borrow_mut().drain(..) {
                claim(id);
            }
        },
    );
    let mut run = record.into_inner();
    run.fault = outcome.err();
    run
}

fn queued(_: &Incoming) -> Delivered {
    Delivered::Queued
}

/// An update nothing acts on is never handed over, yet the next poll asks
/// past it: Telegram would otherwise send it back on every poll, forever.
#[test]
fn an_unsupported_update_is_skipped_but_the_offset_moves_past_it() {
    let run = serve_script(
        Some(4),
        vec![Ok(vec![unsupported(5), unsupported(6)])],
        queued,
        Foreground::AtOnce,
    );
    assert!(run.handed.is_empty());
    assert_eq!(run.log, ["fetch 5 0", "fetch 7 25"]);
}

/// Handing an update over is not enough to ask past it: the next poll waits
/// for the inbox's claim, so an update the claim never made is sent again
/// rather than forgotten by Telegram.
#[test]
fn the_next_poll_waits_for_the_claim_of_what_was_handed_over() {
    let run = serve_script(
        None,
        vec![Ok(vec![message(5, 42, "hi"), unsupported(6)])],
        queued,
        Foreground::OnWait,
    );
    assert_eq!(run.handed, ["5"]);
    assert_eq!(run.log, ["fetch 0 0", "claim 5", "fetch 7 25"]);
    assert_eq!(run.slept, CLAIM_CHECK);
}

/// A claim that never comes is waited out, then the poll starts again from
/// the claims: the unclaimed update comes back instead of being forgotten,
/// and so does an update after it that was passed over.
#[test]
fn an_unclaimed_update_is_asked_for_again_after_the_wait() {
    let run = serve_script(
        Some(4),
        vec![Ok(vec![message(5, 42, "hi"), unsupported(6)])],
        queued,
        Foreground::Never,
    );
    assert_eq!(run.log, ["fetch 5 0", "fetch 5 25"]);
    assert!(run.slept >= CLAIM_WAIT);
}

/// A chat that is not the paired one is never handed over for a claim, and
/// the poll moves past it as past any other update left out.
#[test]
fn a_refused_chat_is_passed_over_without_a_claim() {
    let run = serve_script(
        Some(4),
        vec![Ok(vec![message(5, 7, "intruder"), message(6, 42, "hi")])],
        |incoming| {
            if incoming.sender.conversation_id == "42" {
                Delivered::Queued
            } else {
                Delivered::Refused
            }
        },
        Foreground::AtOnce,
    );
    assert_eq!(run.handed, ["5", "6"]);
    assert_eq!(run.log, ["fetch 5 0", "claim 6", "fetch 7 25"]);

    let run = serve_script(
        Some(4),
        vec![Ok(vec![message(5, 7, "intruder")])],
        |_| Delivered::Refused,
        Foreground::Never,
    );
    assert_eq!(run.log, ["fetch 5 0", "fetch 6 25"]);
    assert_eq!(run.slept, Duration::ZERO, "nothing to wait for");
    assert!(
        run.released.is_empty(),
        "a message has no button to release"
    );
}

/// A tap from a chat that is not the paired one, such as a button left in
/// the chat paired before, is still answered so it stops spinning.
#[test]
fn a_refused_tap_is_answered_without_being_handed_on() {
    let tap = |update_id, chat_id: i64, callback_id: &str| Update {
        update_id,
        kind: UpdateKind::Callback {
            chat_id,
            callback_id: callback_id.into(),
            data: "perm:9:allow".into(),
            message_id: 8,
            message_text: "Allow?".into(),
        },
    };
    let run = serve_script(
        Some(4),
        vec![Ok(vec![tap(5, 7, "cb-stranger"), tap(6, 42, "cb-paired")])],
        |incoming| {
            if incoming.sender.conversation_id == "42" {
                Delivered::Queued
            } else {
                Delivered::Refused
            }
        },
        Foreground::AtOnce,
    );
    assert_eq!(run.released, ["cb-stranger"]);
    assert_eq!(run.log, ["fetch 5 0", "claim 6", "fetch 7 25"]);
}

/// A refusal the backoff cannot outwait ends the session at once, so the
/// worker's status shows it instead of staying at connecting: an unknown
/// token fails the connection, and a webhook on the bot is retried.
#[test]
fn a_refused_token_or_a_webhook_ends_the_session() {
    let api = |code| ClientError::Api {
        code,
        description: "refused".into(),
    };
    for (code, rejected) in [(401, true), (404, true), (409, false)] {
        let run = serve_script(Some(9), vec![Err(api(code))], queued, Foreground::AtOnce);
        assert_eq!(run.log, ["fetch 10 0"], "{code}");
        assert_eq!(run.ready, 0, "{code}");
        assert_eq!(
            matches!(run.fault, Some(TransportError::Rejected(_))),
            rejected,
            "{code}"
        );
        assert!(run.fault.is_some(), "{code}");
    }
    let run = serve_script(Some(9), vec![Err(api(502))], queued, Foreground::AtOnce);
    assert!(run.fault.is_none(), "a server error is waited out");
}

/// A failed poll is retried from the same offset after the backoff, and the
/// session reports itself ready only once Telegram has answered.
#[test]
fn a_failed_poll_backs_off_and_asks_for_the_same_offset_again() {
    let run = serve_script(
        Some(9),
        vec![
            Err(ClientError::Transport("reset".into())),
            Err(ClientError::Transport("reset".into())),
            Ok(Vec::new()),
        ],
        queued,
        Foreground::AtOnce,
    );
    assert_eq!(
        run.log,
        ["fetch 10 0", "fetch 10 0", "fetch 10 0", "fetch 10 25"]
    );
    assert_eq!(run.slept, Duration::from_secs(1 + 2));
    assert_eq!(run.ready, 1);
}

/// A worker that is gone ends the session at once, mid-batch.
#[test]
fn a_closed_worker_ends_the_session() {
    let run = serve_script(
        None,
        vec![Ok(vec![message(5, 42, "a"), message(6, 42, "b")])],
        |_| Delivered::Closed,
        Foreground::AtOnce,
    );
    assert_eq!(run.handed, ["5"]);
    assert_eq!(run.log, ["fetch 0 0"]);
}

/// An interrupt raised while waiting for a claim ends the session without
/// asking Telegram past the unclaimed update.
#[test]
fn an_interrupt_during_the_claim_wait_ends_the_session() {
    let interrupt = AtomicBool::new(false);
    let mut fetched = Vec::new();
    serve(
        &interrupt,
        || None,
        |_| Delivered::Queued,
        || {},
        |_| {},
        |offset, _| {
            fetched.push(offset);
            Ok(vec![message(5, 42, "hi")])
        },
        |_| interrupt.store(true, Ordering::SeqCst),
    )
    .unwrap();
    assert_eq!(fetched, [0]);
}

/// Each update shape maps onto the incoming event the worker serves: a
/// message keeps the message it answers, a tap carries its callback id as the
/// receipt that answers it, and a shape nothing acts on maps to nothing.
#[test]
fn updates_map_to_incoming_events_by_their_chat() {
    let reply = incoming(Update {
        update_id: 11,
        kind: UpdateKind::Message {
            chat_id: -100,
            text: "/pair ABC123".into(),
            reply_to_message_id: Some(77),
        },
    })
    .unwrap();
    assert_eq!(reply.event_id, "11");
    assert_eq!(reply.sender, sender(-100));
    assert!(matches!(
        reply.kind,
        IncomingKind::Message { text, reply_to: Some(to) } if text == "/pair ABC123" && to == "77"
    ));

    let tap = incoming(Update {
        update_id: 12,
        kind: UpdateKind::Callback {
            chat_id: 42,
            callback_id: "cb-1".into(),
            data: "perm:9:allow".into(),
            message_id: 8,
            message_text: "Allow?".into(),
        },
    })
    .unwrap();
    assert_eq!(tap.event_id, "12");
    assert!(matches!(
        tap.kind,
        IncomingKind::Callback { data, message_id, original, receipt: Some(receipt) }
            if data == "perm:9:allow" && message_id == "8" && original == "Allow?" && receipt == "cb-1"
    ));

    assert!(incoming(unsupported(13)).is_none());
}

/// The sender is the chat alone, the shape pairing records and the legacy
/// settings migrate to, so the paired chat is accepted and any other is not.
#[test]
fn authorization_is_by_chat_id_alone() {
    let mut config = ChannelConfig::new("telegram-main".into(), ChannelKind::Telegram);
    config.enabled = true;
    config.recipient = Some(sender(42));
    assert_eq!(
        sender(42),
        RemoteRecipient {
            user_id: "42".into(),
            conversation_id: "42".into(),
            scope_id: String::new(),
            conversation_kind: ConversationKind::Unknown,
        }
    );
    assert!(config.accepts(&incoming(message(1, 42, "hi")).unwrap().sender));
    assert!(!config.accepts(&incoming(message(2, 43, "hi")).unwrap().sender));
}

#[test]
fn the_cursor_starts_past_the_claims_and_never_moves_back() {
    let mut cursor = Cursor::default();
    assert_eq!(cursor.offset(None), 0);
    assert_eq!(cursor.offset(Some(4)), 5);
    cursor.pass(9);
    assert_eq!(cursor.offset(Some(4)), 10);
    cursor.pass(3);
    assert_eq!(cursor.offset(Some(12)), 13);
}
