//! A paired Telegram channel for tests that need the phone to be reachable,
//! and the outgoing queue its messages land on instead of the wire.

use super::outbound::{Pending, finish, prepare};
use super::{RemoteChannels, reconcile};
use crate::remote_channel::bridge::Outbound;
use crate::remote_channel::cards::SendOutcome;
use crate::remote_channel::command::CommandState;
use crate::remote_channel::runtime::Status;
use crate::settings_store::SettingsStore;
use daruda_config::remote::{ChannelConfig, ChannelKind, ConversationKind, RemoteRecipient};
use futures::StreamExt as _;
use futures::channel::mpsc::{TryRecvError, UnboundedReceiver, unbounded};
use gpui::App;
use std::collections::HashMap;

/// The fixture's Telegram channel id.
pub(crate) const TELEGRAM: &str = "telegram";

/// Install the remote channels for `config`'s channels, replacing any already
/// installed, each enabled one serving a live bot session. What any connection queues arrives on the
/// returned receiver; nothing is sent.
pub(crate) fn install(config: daruda_config::Config, cx: &mut App) -> UnboundedReceiver<Pending> {
    SettingsStore::init(cx);
    cx.global_mut::<SettingsStore>()
        .set_user_for_testing(config);
    let (events, _) = unbounded();
    let (outbound, receiver) = unbounded();
    cx.set_global(RemoteChannels {
        connections: HashMap::new(),
        events,
        outbound,
        applied: None,
        handoffs: HashMap::new(),
        threads: crate::remote_channel::threads::state::Threads::load(),
        home: Default::default(),
    });
    serve(cx);
    receiver
}

/// Apply the live settings to the installed channels, as the settings
/// observer does, and give every connection still without a bot session a
/// live one, as its worker would. Nothing happens before the channels are
/// installed.
pub(crate) fn serve(cx: &mut App) {
    if !cx.has_global::<RemoteChannels>() {
        return;
    }
    reconcile(cx);
    let mut changed = false;
    for connection in cx.global_mut::<RemoteChannels>().connections.values_mut() {
        if connection.bot.is_none() {
            changed |= connection.publish_bot(super::tests::ready_bot());
        }
    }
    // As the worker's ready event does: a new identity is offered what the
    // phone was not yet shown.
    if changed {
        crate::remote_channel::offer_unseen_cards_again(cx);
    }
}

/// The Telegram channel the migration makes of `[telegram]`: `chat_id` is
/// both the person and the conversation.
pub(crate) fn telegram_channel(enabled: bool, chat_id: Option<i64>) -> ChannelConfig {
    let mut channel = ChannelConfig::new(TELEGRAM.into(), ChannelKind::Telegram);
    channel.enabled = enabled;
    channel.recipient = chat_id.map(|chat| RemoteRecipient {
        user_id: chat.to_string(),
        conversation_id: chat.to_string(),
        scope_id: String::new(),
        conversation_kind: ConversationKind::Unknown,
    });
    channel
}

/// Add the Telegram channel, paired with chat 42, to remote channels already
/// installed, serving a live bot session like the others.
pub(crate) fn add_telegram(cx: &mut App) {
    let mut config = SettingsStore::global(cx).user().clone();
    config
        .remote
        .channels
        .push(telegram_channel(true, Some(42)));
    cx.global_mut::<SettingsStore>()
        .set_user_for_testing(config);
    serve(cx);
}

/// The fixture's Telegram channel in `config`.
pub(crate) fn telegram_mut(config: &mut daruda_config::Config) -> &mut ChannelConfig {
    config
        .remote
        .channels
        .iter_mut()
        .find(|channel| channel.id == TELEGRAM)
        .expect("the Telegram channel")
}

/// Install the remote channels with one Telegram channel, keeping the rest of
/// the user's settings. Unpaired (`chat_id` `None`) or disabled, the phone
/// cannot be reached.
pub(crate) fn install_telegram(enabled: bool, chat_id: Option<i64>, cx: &mut App) -> TestOutbox {
    SettingsStore::init(cx);
    let mut config = SettingsStore::global(cx).user().clone();
    config
        .remote
        .channels
        .retain(|channel| channel.kind != ChannelKind::Telegram);
    config
        .remote
        .channels
        .push(telegram_channel(enabled, chat_id));
    TestOutbox {
        receiver: install(config, cx),
    }
}

/// A paired Telegram channel that relays whether or not the person is away,
/// so every card is delivered.
pub(crate) fn install_reachable_telegram(cx: &mut App) -> TestOutbox {
    let outbox = install_telegram(true, Some(42), cx);
    set_only_when_away(false, cx);
    outbox
}

/// Change the Telegram channel's presence policy in the live settings, and
/// apply it.
pub(crate) fn set_only_when_away(only_when_away: bool, cx: &mut App) {
    let mut config = SettingsStore::global(cx).user().clone();
    for channel in &mut config.remote.channels {
        if channel.id == TELEGRAM {
            channel.only_when_away = only_when_away;
        }
    }
    cx.global_mut::<SettingsStore>()
        .set_user_for_testing(config);
    serve(cx);
}

/// The Telegram connection's command state: its selection, ordinal table and
/// pinged panes.
pub(crate) fn command_state(cx: &mut App) -> &mut CommandState {
    cx.global_mut::<RemoteChannels>()
        .connections
        .get_mut(TELEGRAM)
        .expect("the Telegram connection")
        .core
        .command_state_mut()
}

/// How many approval tokens every connection still holds. A settled card
/// leaves none, which keeps a bounded table from evicting a live card's
/// buttons.
pub(crate) fn approval_tokens(cx: &App) -> usize {
    cx.try_global::<RemoteChannels>().map_or(0, |channels| {
        channels
            .connections
            .values()
            .map(|connection| connection.desk.borrow().approval_token_count())
            .sum()
    })
}

/// Hand the Telegram bot to another daruda for a while; the returned call
/// takes it back, as the worker does once the other daruda lets go.
pub(crate) fn lend_bot_elsewhere(cx: &mut App) -> impl FnOnce(&mut App) + use<> {
    let connection = cx
        .global_mut::<RemoteChannels>()
        .connections
        .get_mut(TELEGRAM)
        .expect("the Telegram connection");
    let status = std::mem::replace(&mut connection.status, Status::HeldElsewhere);
    move |cx: &mut App| {
        if let Some(connection) = cx
            .global_mut::<RemoteChannels>()
            .connections
            .get_mut(TELEGRAM)
        {
            connection.status = status;
        }
    }
}

/// What the Telegram connection queued, in order.
pub(crate) struct TestOutbox {
    receiver: UnboundedReceiver<Pending>,
}

impl futures::Stream for TestOutbox {
    type Item = Outbound;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Outbound>> {
        self.get_mut()
            .receiver
            .poll_next_unpin(cx)
            .map(|pending| pending.map(|pending| pending.outbound))
    }
}

impl TestOutbox {
    pub(crate) fn try_recv(&mut self) -> Result<Outbound, TryRecvError> {
        self.receiver.try_recv().map(|pending| pending.outbound)
    }

    /// Prepare the next queued message as its send would, and hand back the
    /// step that records it delivered as message `message_id`. `None` when
    /// nothing is queued or preparation drops it.
    pub(crate) fn begin_send(
        &mut self,
        message_id: i64,
        cx: &mut App,
    ) -> Option<impl FnOnce(&mut App) + use<>> {
        self.begin_send_with(SendOutcome::Delivered(message_id), cx)
    }

    /// [`Self::begin_send`] with the send ending in `outcome`.
    pub(crate) fn begin_send_with(
        &mut self,
        outcome: SendOutcome<i64>,
        cx: &mut App,
    ) -> Option<impl FnOnce(&mut App) + use<>> {
        let pending = self.receiver.try_recv().ok()?;
        let prepared = prepare(&pending, cx)?;
        let outcome = match outcome {
            SendOutcome::Delivered(id) => {
                SendOutcome::Delivered(prepared.parts(vec![id.to_string()]))
            }
            SendOutcome::Unconfirmed => SendOutcome::Unconfirmed,
            SendOutcome::NotSent => SendOutcome::NotSent,
        };
        let pane = prepared.pane();
        Some(move |cx: &mut App| finish(&pending, pane, outcome, cx))
    }
}
