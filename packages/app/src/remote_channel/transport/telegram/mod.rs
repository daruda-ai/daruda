//! Telegram Bot API adapter: a `getUpdates` long-poll session, HTML sends
//! with a plain-text fallback, message edits, and answered button taps.

use super::{Credentials, Message, Result, SentPart, TransportError};
use crate::remote_channel::bridge::{InlineKeyboard, MessageTail, PreparedPing};
use crate::remote_channel::cards::EditFailure;
use crate::remote_channel::trace;
use daruda_config::remote::RemoteRecipient;
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;

pub(crate) mod client;
mod markdown;
mod session;
pub(crate) mod update_trace;

pub(crate) use session::session;

/// Telegram long-poll duration per `getUpdates` call. Telegram recommends
/// keeping this well under typical proxy/firewall idle timeouts.
pub(crate) const POLL_TIMEOUT_SECS: u64 = 25;

/// Post `message` to the paired chat as Telegram HTML, falling back to plain
/// text only when Telegram refuses the markup. One message, one part: the
/// text it shows is the plain body, which a settling edit keeps.
pub(crate) fn send(
    credentials: &Credentials,
    recipient: &RemoteRecipient,
    message: Message,
    mut on_sent: impl FnMut(SentPart),
) -> Result<Vec<String>> {
    let chat_id = chat_id(recipient).map_err(TransportError::Message)?;
    let PreparedPing {
        header,
        tail,
        keyboard,
    } = message;
    let buttons = keyboard.is_some();
    let id = post_formatted(&header, &tail, keyboard, |text, parse_mode, keyboard| {
        client::send_message(&credentials.bot, chat_id, text, parse_mode, keyboard)
    })
    .map_err(|error| TransportError::Message(error.to_string()))?
    .to_string();
    on_sent(SentPart {
        id: id.clone(),
        text: plain_body(&header, &tail),
        buttons,
    });
    Ok(vec![id])
}

/// Rewrite a sent message to say how it settled, dropping its buttons.
pub(crate) fn edit(
    credentials: &Credentials,
    recipient: &RemoteRecipient,
    message_id: &str,
    original: &str,
    label: &str,
) -> std::result::Result<(), EditFailure> {
    let chat_id = chat_id(recipient).map_err(EditFailure::Gone)?;
    let message_id = message_id
        .parse::<i64>()
        .map_err(|_| EditFailure::Gone("Telegram message id is not a number".into()))?;
    let body = crate::remote_channel::dispatch::target::compose_edit_body(original, label);
    client::edit_message_text(&credentials.bot, chat_id, message_id, &body)
}

/// Answer the tap `receipt` names with `label` as a toast, which also stops
/// the button's spinner on the phone.
pub(crate) fn answer_tap(credentials: &Credentials, receipt: &str, label: &str) -> Result<bool> {
    client::answer_callback(&credentials.bot, receipt, Some(label))
        .map(|()| true)
        .map_err(|error| TransportError::Message(error.to_string()))
}

/// Answer the tap `receipt` names with no toast.
pub(crate) fn release_tap(credentials: &Credentials, receipt: &str) -> Result<()> {
    client::answer_callback(&credentials.bot, receipt, None)
        .map_err(|error| TransportError::Message(error.to_string()))
}

/// The chat a recipient names. Telegram's chat id is both its person and its
/// conversation.
fn chat_id(recipient: &RemoteRecipient) -> std::result::Result<i64, String> {
    recipient
        .conversation_id
        .parse()
        .map_err(|_| "Telegram chat id is not a number".to_string())
}

/// `header` above `tail`; a message without a header is its tail alone.
fn join(header: &str, tail: String) -> String {
    if header.is_empty() {
        tail
    } else {
        format!("{header}\n{tail}")
    }
}

/// The plain-text body for `header`/`tail`: verbatim, no escaping or Markdown
/// parsing. What [`post_formatted`] falls back to when Telegram refuses the
/// HTML attempt.
pub(crate) fn plain_body(header: &str, tail: &MessageTail) -> String {
    let tail_text = match tail {
        MessageTail::Plain(t) | MessageTail::Markdown(t) => t.as_str(),
    };
    join(header, tail_text.to_owned())
}

/// The Telegram-HTML body for `header`/`tail`. `header` and a
/// `MessageTail::Plain` tail are HTML-escaped only, never Markdown-parsed;
/// a `MessageTail::Markdown` tail is run through the full converter — see
/// [`MessageTail`]'s doc comment for why running the Markdown parser over
/// plain administrative text (a pane title, a tool name, a raw command) is
/// wrong, not just unnecessary.
pub(crate) fn html_body(header: &str, tail: &MessageTail) -> String {
    let html_header = markdown::escape_text(header);
    let html_tail = match tail {
        MessageTail::Plain(t) => markdown::escape_text(t),
        MessageTail::Markdown(t) => markdown::to_telegram_html(t),
    };
    join(&html_header, html_tail)
}

/// Post `header`/`tail` as Telegram HTML, resending it as plain text only when
/// Telegram refused the markup. Any other failure may have posted the message
/// — a timeout can land after Telegram took it — and a second copy would offer
/// the same buttons while only one copy is ever edited when the card settles.
pub(crate) fn post_formatted(
    header: &str,
    tail: &MessageTail,
    keyboard: Option<InlineKeyboard>,
    mut post: impl FnMut(
        &str,
        Option<&str>,
        Option<InlineKeyboard>,
    ) -> std::result::Result<i64, client::ClientError>,
) -> std::result::Result<i64, client::ClientError> {
    let html = html_body(header, tail);
    match post(&html, Some("HTML"), keyboard.clone()) {
        Err(error) if error.is_markup_refusal() => {
            trace::delivery("send.html_rejected", || format!("error={error}"));
            post(&plain_body(header, tail), None, keyboard)
        }
        sent => sent,
    }
}

/// How long one "unauthorized inbound" line suppresses the next.
///
/// A bot's username is publicly discoverable, so anyone can send it messages —
/// and `ErrorReport::dedup` does *not* help here: `LogWriter` writes every
/// report it is given, and `dedup_key` only merges toasts (see
/// `workspace::error::toast`). Without a real window, a probing sender writes
/// one NDJSON line per message and drowns genuine diagnostics.
const UNAUTHORIZED_LOG_WINDOW: std::time::Duration = std::time::Duration::from_secs(300);

/// Note an inbound from an unpaired chat, at most once per
/// [`UNAUTHORIZED_LOG_WINDOW`]. Worth recording at all — it is the only signal
/// that someone found the bot — but not worth one line per message. Kept to
/// Telegram: a shared Slack or Discord channel carries other members' talk as
/// a matter of course, which says nothing about the bot being found.
pub(crate) fn log_unauthorized_inbound() {
    use std::sync::Mutex;
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);

    // Ahead of the rate limit on purpose: the limit exists to keep the shared
    // NDJSON log readable, and an opt-in trace wants every occurrence.
    trace::delivery("inbound.unauthorized", || "dropped=1".to_string());

    let now = std::time::Instant::now();
    {
        let Ok(mut last) = LAST.lock() else {
            return;
        };
        if last.is_some_and(|t| now.duration_since(t) < UNAUTHORIZED_LOG_WINDOW) {
            return;
        }
        *last = Some(now);
    }
    LogWriter::log(
        ErrorReport::new("Telegram message from an unauthorized chat ignored")
            .severity(ErrorSeverity::Info)
            .at(file!(), line!())
            .dedup("telegram.unauthorized")
            .build(),
    );
}

#[cfg(test)]
mod tests;
