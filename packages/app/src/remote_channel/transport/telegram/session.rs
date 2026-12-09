//! The `getUpdates` long poll as a worker session. Telegram forgets an
//! update once a poll asks past it, so the offset moves only past what is
//! safe to forget: an update the inbox claimed, or one never handed over (a
//! kind nothing acts on, or a chat that is not the paired one). After each
//! batch the session waits for the foreground's claims before polling again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use daruda_config::remote::{ConversationKind, RemoteRecipient};
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;

use super::client::{self, ClientError, Update, UpdateKind};
use super::{POLL_TIMEOUT_SECS, log_unauthorized_inbound, update_trace};
use crate::remote_channel::backoff::ErrorBackoff;
use crate::remote_channel::trace;
use crate::remote_channel::transport::{
    Credentials, Delivered, Incoming, IncomingKind, Result, TransportError,
};

/// How often a wait looks for the claims it waits on, or for an interrupt.
/// Short: a claim usually lands within milliseconds, and the next poll waits
/// on it.
const CLAIM_CHECK: Duration = Duration::from_millis(20);

/// How often a failed poll's backoff looks for an interrupt.
const PAUSE_CHECK: Duration = Duration::from_millis(250);

/// The longest a session waits for the claims of the updates it handed over
/// before polling again from what is claimed. A backstop, not a pace: a claim
/// is made or the session interrupted well within it. Polling again then
/// asks Telegram for the unclaimed updates once more, which the inbox claims
/// only once, so nothing is lost or run twice.
const CLAIM_WAIT: Duration = Duration::from_secs(60);

/// Serve the bot until `interrupt` is raised or the worker is gone.
/// `claimed` reads the inbox's highest claimed update id; `deliver` says
/// whether an update was queued for a claim; `ready` runs at the first
/// answered poll. A refused tap is answered empty, or its button spins until
/// Telegram gives up on it. A failed poll is retried here, paced by [`ErrorBackoff`],
/// so a dropped long poll costs a second, not the worker's reconnect delay.
pub(crate) fn session(
    credentials: &Credentials,
    interrupt: &AtomicBool,
    claimed: impl Fn() -> Option<i64>,
    deliver: impl FnMut(Incoming) -> Delivered,
    ready: impl FnOnce(),
) -> Result<()> {
    serve(
        interrupt,
        claimed,
        deliver,
        ready,
        |receipt| {
            if let Err(error) = client::answer_callback(&credentials.bot, receipt, None) {
                trace::delivery("tap.release_failed", || format!("error={error}"));
            }
        },
        |offset, timeout| client::get_updates(&credentials.bot, offset, timeout),
        std::thread::sleep,
    )
}

/// [`session`], with the Bot API's `getUpdates` and the passage of time
/// passed in, so tests can script both.
fn serve(
    interrupt: &AtomicBool,
    claimed: impl Fn() -> Option<i64>,
    mut deliver: impl FnMut(Incoming) -> Delivered,
    ready: impl FnOnce(),
    mut release: impl FnMut(&str),
    mut fetch: impl FnMut(i64, u64) -> std::result::Result<Vec<Update>, ClientError>,
    mut sleep: impl FnMut(Duration),
) -> Result<()> {
    let mut ready = Some(ready);
    let mut backoff = ErrorBackoff::new();
    let mut cursor = Cursor::default();
    while !interrupt.load(Ordering::SeqCst) {
        let offset = cursor.offset(claimed());
        // The first poll answers at once, so the session reports itself
        // connected without first waiting out an idle long poll.
        let timeout = if ready.is_some() {
            0
        } else {
            POLL_TIMEOUT_SECS
        };
        let updates = match fetch(offset, timeout) {
            Ok(updates) => updates,
            Err(error) => {
                trace::delivery("poll.failed", || format!("offset={offset} error={error}"));
                if let Some(fault) = lasting_fault(&error) {
                    return Err(fault);
                }
                LogWriter::log(
                    ErrorReport::new("Telegram getUpdates failed")
                        .severity(ErrorSeverity::Info)
                        .from_error(&error)
                        .at(file!(), line!())
                        .dedup("telegram.get_updates")
                        .build(),
                );
                if !pause(interrupt, backoff.delay(), &mut sleep) {
                    return Ok(());
                }
                continue;
            }
        };
        backoff.reset();
        if let Some(ready) = ready.take() {
            ready();
        }
        // `pid` because a debug build and an installed build can both poll;
        // without it a line cannot be attributed.
        trace::delivery("poll", || {
            format!(
                "offset={offset} count={} pid={}",
                updates.len(),
                std::process::id()
            )
        });
        let Some(last) = updates.last().map(|update| update.update_id) else {
            continue;
        };
        let mut queued = None;
        for update in updates {
            let update_id = update.update_id;
            trace::delivery("inbound", || {
                format!(
                    "update_id={update_id} kind={} chat_id={} payload={}",
                    update_trace::kind_name(&update.kind),
                    trace::opt(update_trace::chat_id(&update.kind)),
                    update_trace::payload(&update.kind)
                )
            });
            let Some(incoming) = incoming(update) else {
                continue;
            };
            let receipt = match &incoming.kind {
                IncomingKind::Callback { receipt, .. } => receipt.clone(),
                IncomingKind::Message { .. } => None,
            };
            match deliver(incoming) {
                Delivered::Queued => queued = Some(update_id),
                Delivered::Refused => {
                    log_unauthorized_inbound();
                    if let Some(receipt) = receipt {
                        release(&receipt);
                    }
                }
                Delivered::Closed => return Ok(()),
            }
        }
        let caught_up = match queued {
            None => true,
            Some(queued) => match await_claim(interrupt, &claimed, queued, &mut sleep) {
                Wait::Claimed => true,
                // Polled again from the claims: the unclaimed updates come
                // back, and the inbox turns their second copies away.
                Wait::TimedOut => false,
                Wait::Interrupted => return Ok(()),
            },
        };
        if caught_up {
            cursor.pass(last);
        }
    }
    Ok(())
}

/// A refusal the session's own backoff cannot outwait, handed to the worker
/// so its status shows it: a token Telegram does not know fails the
/// connection, and a webhook or a poller outside daruda on the same bot
/// (409) is retried as the worker retries a dropped connection.
fn lasting_fault(error: &ClientError) -> Option<TransportError> {
    match error {
        ClientError::Api {
            code: 401 | 404, ..
        } => Some(TransportError::Rejected(error.to_string())),
        ClientError::Api { code: 409, .. } => Some(TransportError::Message(error.to_string())),
        _ => None,
    }
}

/// Where the next poll starts, apart from what the inbox has claimed.
#[derive(Debug, Default, PartialEq, Eq)]
struct Cursor {
    /// The first update id past every update this session saw and either
    /// left out or saw claimed. Kept only for the session: a new one starts
    /// from the claims, and sees the left-out updates once more.
    passed: i64,
}

impl Cursor {
    /// The `getUpdates` offset: past both the inbox's claims and what this
    /// session has passed. With neither, Telegram starts from its oldest.
    fn offset(&self, claimed: Option<i64>) -> i64 {
        let claimed = claimed.map_or(0, |max| max.saturating_add(1));
        self.passed.max(claimed)
    }

    /// Move past update `id` and every one before it.
    fn pass(&mut self, id: i64) {
        self.passed = self.passed.max(id.saturating_add(1));
    }
}

enum Wait {
    Claimed,
    TimedOut,
    Interrupted,
}

/// Wait until the inbox has claimed update `id`. The foreground claims the
/// updates of one connection in order, so `id` being claimed means every
/// update handed over before it is too.
fn await_claim(
    interrupt: &AtomicBool,
    claimed: &impl Fn() -> Option<i64>,
    id: i64,
    sleep: &mut impl FnMut(Duration),
) -> Wait {
    let mut waited = Duration::ZERO;
    loop {
        if claimed().is_some_and(|max| max >= id) {
            return Wait::Claimed;
        }
        if interrupt.load(Ordering::SeqCst) {
            return Wait::Interrupted;
        }
        if waited >= CLAIM_WAIT {
            trace::delivery("claim.wait_expired", || format!("update_id={id}"));
            return Wait::TimedOut;
        }
        sleep(CLAIM_CHECK);
        waited += CLAIM_CHECK;
    }
}

/// Wait out `delay`, or less when interrupted. Whether the session goes on.
fn pause(interrupt: &AtomicBool, delay: Duration, sleep: &mut impl FnMut(Duration)) -> bool {
    let mut waited = Duration::ZERO;
    while waited < delay {
        if interrupt.load(Ordering::SeqCst) {
            return false;
        }
        let step = PAUSE_CHECK.min(delay - waited);
        sleep(step);
        waited += step;
    }
    !interrupt.load(Ordering::SeqCst)
}

/// The incoming event an update carries, or `None` for a kind nothing acts
/// on. A tap's receipt is its callback query id, which answering it needs.
fn incoming(update: Update) -> Option<Incoming> {
    let (chat_id, kind) = match update.kind {
        UpdateKind::Message {
            chat_id,
            text,
            reply_to_message_id,
        } => (
            chat_id,
            IncomingKind::Message {
                text,
                reply_to: reply_to_message_id.map(|id| id.to_string()),
            },
        ),
        UpdateKind::Callback {
            chat_id,
            callback_id,
            data,
            message_id,
            message_text,
        } => (
            chat_id,
            IncomingKind::Callback {
                data,
                message_id: message_id.to_string(),
                original: message_text,
                receipt: Some(callback_id),
            },
        ),
        UpdateKind::Unsupported => return None,
    };
    Some(Incoming {
        event_id: update.update_id.to_string(),
        sender: sender(chat_id),
        kind,
    })
}

/// Who an update in `chat_id` is from. Telegram is authorized by chat alone,
/// so the chat names both the person and the conversation, as pairing and the
/// legacy settings record them.
fn sender(chat_id: i64) -> RemoteRecipient {
    RemoteRecipient {
        user_id: chat_id.to_string(),
        conversation_id: chat_id.to_string(),
        scope_id: String::new(),
        conversation_kind: ConversationKind::Unknown,
    }
}

#[cfg(test)]
mod tests;
