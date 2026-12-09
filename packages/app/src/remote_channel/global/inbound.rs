use super::RemoteChannels;
use crate::remote_channel::{
    self,
    dispatch::{self, Edit, Effect},
    pairing::pair_code,
    runtime::{BotSession, WorkerEvent, channel_key},
    threads::route,
    transport::{self, IncomingKind, Message},
};
use crate::settings_store::SettingsStore;
use crate::surface::strings as s;
use daruda_config::remote::ChannelKind;
use daruda_store::inbox::{
    ChannelKey, CommitError, Committed, InboxId, InboxMachine, InboxRejected, InboxStore,
};
use futures::channel::mpsc::UnboundedReceiver;
use gpui::App;
use std::sync::Arc;

type ClaimResult = Result<Committed<InboxMachine>, CommitError<InboxRejected>>;

/// What claiming one incoming command came to.
enum Claimed {
    /// Claimed now; act on it with this bot.
    Ready(Arc<BotSession>),
    /// Already handled, or no longer this connection's to handle.
    Skip,
    /// The writer failed before the claim was durable. The command is kept and
    /// claimed again once the inbox reopens, as Telegram retries its update:
    /// both gateways acknowledge an event before it reaches here, so neither
    /// Slack nor Discord will send it again.
    Retry,
}

mod queue;
use queue::serve_events;

/// Events from a replaced or disabled connection's worker are stale.
fn live_generation(id: &str, generation: uuid::Uuid, cx: &App) -> bool {
    cx.global::<RemoteChannels>()
        .live(id, cx)
        .is_some_and(|connection| connection.generation == generation)
}

fn live_session(id: &str, generation: uuid::Uuid, bot: &Arc<BotSession>, cx: &App) -> bool {
    cx.global::<RemoteChannels>()
        .live(id, cx)
        .is_some_and(|connection| connection.runs(generation, bot))
}

async fn claim_incoming<F: Future<Output = ClaimResult>>(
    id: &str,
    generation: uuid::Uuid,
    event_id: &str,
    claim: &impl Fn(&InboxStore, ChannelKey, InboxId) -> F,
    cx: &mut gpui::AsyncApp,
) -> Claimed {
    let Some((bot, config)) = cx.update(|cx| {
        let connection = cx.global::<RemoteChannels>().live(id, cx)?;
        let bot = connection.bot.clone()?;
        (connection.generation == generation && bot.is_live())
            .then(|| (bot, connection.config.clone()))
    }) else {
        return Claimed::Skip;
    };
    // A malformed id cannot be deduplicated; acting on it could run a
    // redelivered command twice, so it is dropped with a record.
    let id_in_inbox = match transport::inbox_id(config.kind, event_id) {
        Ok(id_in_inbox) => id_in_inbox,
        Err(error) => {
            remote_channel::log_error(
                "Remote command has an unclaimable event id",
                &error,
                "remote.inbox.event_id",
            );
            return Claimed::Skip;
        }
    };
    let claimed = claim(&bot.inbox, channel_key(config.kind), id_in_inbox);
    finish_claim(id, generation, bot, claimed, cx).await
}

async fn finish_claim(
    id: &str,
    generation: uuid::Uuid,
    bot: Arc<BotSession>,
    claimed: impl Future<Output = ClaimResult>,
    cx: &mut gpui::AsyncApp,
) -> Claimed {
    match claimed.await {
        Ok(_) => {}
        Err(CommitError::Rejected(InboxRejected::Duplicate { .. })) => return Claimed::Skip,
        Err(error) => {
            remote_channel::log_error("Remote command claim failed", &error, "remote.inbox.claim");
            cx.update(|cx| RemoteChannels::recover_inbox(id, generation, &bot, cx));
            return Claimed::Retry;
        }
    }
    cx.update(|cx| {
        // Reconcile changes generation for enabled/kind/recipient changes;
        // an outbound presence preference does not revoke this command.
        let current = live_session(id, generation, &bot, cx);
        if !current {
            return Claimed::Skip;
        }
        if let Some(connection) = cx.global_mut::<RemoteChannels>().connections.get_mut(id) {
            connection.claim_backoff.reset();
        }
        Claimed::Ready(bot)
    })
}

/// Slack and Discord reserve `/` for their own commands, so `!` stands in
/// for it there; Telegram delivers `/` as typed and `!` as plain text.
fn command_text(kind: ChannelKind, text: &str) -> String {
    match (kind, text.strip_prefix('!')) {
        (ChannelKind::Slack | ChannelKind::Discord, Some(command)) => format!("/{command}"),
        _ => text.to_owned(),
    }
}

fn dispatch_claimed(
    id: &str,
    generation: uuid::Uuid,
    bot: &Arc<BotSession>,
    incoming: &transport::Incoming,
    cx: &mut App,
) -> Option<Effect> {
    if !live_session(id, generation, bot, cx) {
        return None;
    }
    let connection = cx.global::<RemoteChannels>().live(id, cx)?;
    if !connection.config.accepts(&incoming.sender) {
        return None;
    }
    let kind = connection.config.kind;
    let routed = match &incoming.kind {
        IncomingKind::Message { text, reply_to } => {
            let text = command_text(kind, text);
            match route::route_message(id, bot, text, reply_to.as_ref(), cx)? {
                Ok(routed) => routed,
                Err(answer) => return Some(answer),
            }
        }
        IncomingKind::Callback { data, .. } => {
            if let Some(effect) = crate::remote_channel::threads::stop::tap(id, bot, data, cx) {
                return Some(effect);
            }
            let connection = cx.global_mut::<RemoteChannels>().connections.get_mut(id)?;
            crate::remote_channel::bridge::Routed::Ready(connection.route_tap(data))
        }
    };
    let aimed = dispatch::target::aim_in_app(routed, cx);
    let effect = dispatch::handle_in_app(aimed, &dispatch::Target(id.into()), cx);
    if let IncomingKind::Callback {
        data, message_id, ..
    } = &incoming.kind
    {
        let connection = cx.global_mut::<RemoteChannels>().connections.get_mut(id)?;
        let managed = matches!(
            &effect,
            Effect::Feedback {
                edit: Edit::ManagedCard,
                ..
            }
        );
        // The callback identifies the message before the send response does.
        connection
            .desk
            .get_mut()
            .note_tap(data, message_id.clone(), managed);
    }
    Some(effect)
}

/// Answer a claimed tap that came to nothing, such as one on an unpaired
/// channel, so its button stops waiting.
async fn release_unserved_tap(
    id: &str,
    bot: &Arc<BotSession>,
    incoming: &IncomingKind,
    cx: &mut gpui::AsyncApp,
) {
    let IncomingKind::Callback {
        receipt: Some(receipt),
        ..
    } = incoming
    else {
        return;
    };
    let kind = cx.update(|cx| {
        cx.global::<RemoteChannels>()
            .connections
            .get(id)
            .map(|connection| connection.config.kind)
    });
    let Some(kind) = kind else {
        return;
    };
    let credentials = bot.credentials.clone();
    let receipt = receipt.clone();
    let result = cx
        .background_executor()
        .spawn(async move { transport::release_tap(kind, &credentials, &receipt) })
        .await;
    if let Err(error) = result {
        remote_channel::log_error("Remote tap release failed", &error, "remote.tap.release");
    }
}

/// The pairing confirmation, saying who else reads the conversation.
fn pair_success(kind: daruda_config::remote::ConversationKind) -> String {
    use daruda_config::remote::ConversationKind;
    match kind {
        ConversationKind::Direct => s::remote_channel::pair_success_direct(),
        ConversationKind::Shared => s::remote_channel::pair_success_shared(),
        ConversationKind::Unknown => s::remote_channel::pair_success(),
    }
}

pub(super) fn spawn(receiver: UnboundedReceiver<WorkerEvent>, cx: &mut App) {
    serve_events(receiver, crate::runs::RunsHost::claim_inbound, cx);
}

/// One command a connection serves in arrival order: from the paired
/// conversation, or a tap on the app's own page.
enum QueuedCommand {
    Incoming(transport::Incoming),
    HomeTap(transport::HomeEvent),
}

/// What serving one command came to.
enum Served {
    Done,
    /// Its claim must be retried on a reopened inbox.
    Retry(QueuedCommand),
}

async fn serve_command<F: Future<Output = ClaimResult>>(
    id: &str,
    generation: uuid::Uuid,
    command: QueuedCommand,
    claim: &impl Fn(&InboxStore, ChannelKey, InboxId) -> F,
    cx: &mut gpui::AsyncApp,
) -> Served {
    match command {
        QueuedCommand::Incoming(incoming) => serve(id, generation, incoming, claim, cx).await,
        QueuedCommand::HomeTap(tap) => serve_home_tap(id, generation, tap, claim, cx).await,
    }
}

/// Claim a tap on the page and carry it out. Claimed like a command because
/// a stop must not run twice when the gateway delivers the tap again; what
/// it came to is shown on the page, never sent to the conversation.
async fn serve_home_tap<F: Future<Output = ClaimResult>>(
    id: &str,
    generation: uuid::Uuid,
    tap: transport::HomeEvent,
    claim: &impl Fn(&InboxStore, ChannelKey, InboxId) -> F,
    cx: &mut gpui::AsyncApp,
) -> Served {
    let bot = match claim_incoming(id, generation, &tap.event_id, claim, cx).await {
        Claimed::Ready(bot) => bot,
        Claimed::Skip => return Served::Done,
        Claimed::Retry => return Served::Retry(QueuedCommand::HomeTap(tap)),
    };
    if let transport::HomeEventKind::Tap { data } = &tap.kind {
        crate::remote_channel::home::driver::tapped(
            id,
            generation,
            &bot,
            &tap.user_id,
            &tap.team_id,
            data,
            cx,
        )
        .await;
    }
    Served::Done
}

/// Claim one command and carry it out.
async fn serve<F: Future<Output = ClaimResult>>(
    id: &str,
    generation: uuid::Uuid,
    incoming: transport::Incoming,
    claim: &impl Fn(&InboxStore, ChannelKey, InboxId) -> F,
    cx: &mut gpui::AsyncApp,
) -> Served {
    let bot = match claim_incoming(id, generation, &incoming.event_id, claim, cx).await {
        Claimed::Ready(bot) => bot,
        Claimed::Skip => return Served::Done,
        Claimed::Retry => return Served::Retry(QueuedCommand::Incoming(incoming)),
    };
    let pairing = cx.update(|cx| {
        if !live_session(id, generation, &bot, cx) {
            return None;
        }
        let connection = cx.global_mut::<RemoteChannels>().connections.get_mut(id)?;
        if connection.config.recipient.is_some() {
            return None;
        }
        let IncomingKind::Message { text, .. } = &incoming.kind else {
            return None;
        };
        let matched = connection
            .pairing
            .as_mut()
            .is_some_and(|pairing| pairing.matches(text));
        matched.then_some(connection.config.kind)
    });
    if let Some(kind) = pairing {
        let recipient = incoming.sender.clone();
        let persisted = cx.update(|cx| {
            if !live_session(id, generation, &bot, cx) {
                return false;
            }
            let mut channels = SettingsStore::global(cx).user().remote.channels.clone();
            let Some(channel) = channels.iter_mut().find(|channel| channel.id == id) else {
                return false;
            };
            if channel.recipient.is_some() || !channel.enabled {
                return false;
            }
            channel.recipient = Some(recipient.clone());
            match cx
                .global_mut::<SettingsStore>()
                .apply_patch(daruda_config::SettingsPatch::RemoteChannels(channels))
            {
                Ok(()) => {
                    super::reconcile(cx);
                    true
                }
                Err(error) => {
                    remote_channel::log_error(
                        "Remote pairing failed to persist",
                        &error,
                        "remote.pair.persist",
                    );
                    false
                }
            }
        });
        if persisted {
            let message = Message::plain(pair_success(recipient.conversation_kind), None);
            let result = cx
                .background_executor()
                .spawn(async move { transport::send(kind, &bot.credentials, &recipient, message) })
                .await;
            if let Err(error) = result {
                remote_channel::log_error(
                    "Remote pairing confirmation failed",
                    &error,
                    "remote.pair.confirm",
                );
            }
        }
        return Served::Done;
    }
    // Every pairing attempt stops here, matched or not. A gateway
    // redelivery would otherwise reach an already-paired channel's
    // routing path and inject the code into an agent as a prompt.
    if let IncomingKind::Message { text, .. } = &incoming.kind
        && pair_code(text).is_some()
    {
        return Served::Done;
    }
    let effect = cx.update(|cx| dispatch_claimed(id, generation, &bot, &incoming, cx));
    let Some(effect) = effect else {
        release_unserved_tap(id, &bot, &incoming.kind, cx).await;
        return Served::Done;
    };
    let effect = effect.settled().await;
    let delivery = cx.update(|cx| {
        if !live_session(id, generation, &bot, cx) {
            return None;
        }
        let connection = cx.global::<RemoteChannels>().live(id, cx)?;
        if connection.generation != generation {
            return None;
        }
        let tap = match &incoming.kind {
            IncomingKind::Callback { message_id, .. } => {
                if connection.desk.borrow().untracked(message_id) {
                    Tap::Untracked
                } else {
                    Tap::Settled
                }
            }
            IncomingKind::Message { .. } => Tap::Absent,
        };
        Some((
            connection.config.kind,
            bot.clone(),
            connection.config.recipient.clone()?,
            tap,
        ))
    });
    let Some((kind, bot, recipient, tap)) = delivery else {
        return Served::Done;
    };
    let thread = route::reply_thread(kind, &incoming.kind);
    let result = cx
        .background_executor()
        .spawn(async move {
            let send = |message| {
                route::send_reply(
                    kind,
                    &bot.credentials,
                    &recipient,
                    thread.as_deref(),
                    message,
                )
            };
            match feedback_for(effect, incoming.kind, tap) {
                Feedback::Nothing => Ok(()),
                Feedback::Send(message) => send(message),
                Feedback::Answer { receipt, label } => answered_or(
                    transport::answer_tap(kind, &bot.credentials, &receipt, &label),
                    || send(Message::plain(label.clone(), None)),
                ),
                Feedback::Edit {
                    message_id,
                    original,
                    label,
                    receipt,
                } => {
                    // The tap is answered first, as the edit can be slow; its
                    // failure must not keep the dead buttons on the message.
                    if let Some(receipt) = receipt
                        && let Err(error) =
                            transport::answer_tap(kind, &bot.credentials, &receipt, &label)
                    {
                        remote_channel::log_error(
                            "Remote tap answer failed",
                            &error,
                            "remote.feedback.answer",
                        );
                    }
                    transport::edit(
                        kind,
                        &bot.credentials,
                        &recipient,
                        &message_id,
                        &original,
                        &label,
                    )
                    .map_err(|failure| transport::TransportError::Message(failure.to_string()))
                }
            }
        })
        .await;
    if let Err(error) = result {
        remote_channel::log_error(
            "Remote command feedback failed",
            &error,
            "remote.feedback.send",
        );
    }
    Served::Done
}

/// What one handled effect owes the sender.
#[derive(Debug, PartialEq, Eq)]
enum Feedback {
    Nothing,
    Send(Message),
    /// Answer the tap `receipt` names with `label`, outside the conversation.
    /// A channel without such answers gets `label` as a message instead.
    Answer {
        receipt: String,
        label: String,
    },
    /// Take the dead buttons off the tapped message and say why, answering
    /// the tap first when it carries a receipt.
    Edit {
        message_id: String,
        original: String,
        label: String,
        receipt: Option<String>,
    },
}

/// Who rewrites the tapped message, if anyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tap {
    /// A message, not a button.
    Absent,
    /// A settlement edit owns the message; a tap racing it must not replace
    /// the settled result with a competing label.
    Settled,
    /// No settlement will ever edit the message (a card from an earlier
    /// process, or one whose tokens were dropped), so its buttons are removed
    /// here or they stay tappable forever.
    Untracked,
}

/// Live cards settle through their shared ledger; feedback rewrites only a
/// tapped card the ledger does not own. A tap with a receipt is answered on
/// it rather than with a message, and every such tap is answered, even one a
/// card settlement owns, so the person's button stops waiting.
fn feedback_for(effect: Effect, kind: IncomingKind, tap: Tap) -> Feedback {
    let receipt = match &kind {
        IncomingKind::Callback { receipt, .. } => receipt.clone(),
        IncomingKind::Message { .. } => None,
    };
    let say = |label: String| match receipt.clone() {
        Some(receipt) => Feedback::Answer { receipt, label },
        None => Feedback::Send(Message::plain(label, None)),
    };
    let stale = |label: String| match (kind, tap) {
        (
            IncomingKind::Callback {
                message_id,
                original,
                receipt,
                ..
            },
            Tap::Untracked,
        ) => Feedback::Edit {
            message_id,
            original,
            label,
            receipt,
        },
        _ => say(label),
    };
    match effect {
        Effect::Reply(reply) => Feedback::Send(Message::plain(reply.text, reply.keyboard)),
        Effect::Feedback {
            label,
            edit: Edit::ManagedCard,
        } => match receipt.clone() {
            Some(receipt) => Feedback::Answer { receipt, label },
            None => Feedback::Nothing,
        },
        Effect::Feedback {
            label,
            edit: Edit::StaleCard,
        } => stale(label),
        Effect::Feedback {
            label,
            edit: Edit::KeepButtons,
        } => say(label),
        Effect::None if tap != Tap::Absent => stale(s::remote_channel::stale_callback()),
        Effect::None => Feedback::Nothing,
        // The loop settles an effect before asking what it is owed; one that
        // is still waiting has nothing to send yet.
        Effect::Later(_) => Feedback::Nothing,
    }
}

/// The outcome of answering a tap, falling back to `send` when the channel
/// answers taps only in the conversation.
fn answered_or(
    answered: transport::Result<bool>,
    send: impl FnOnce() -> transport::Result<()>,
) -> transport::Result<()> {
    match answered {
        Ok(true) => Ok(()),
        Ok(false) => send(),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
