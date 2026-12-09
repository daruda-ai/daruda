//! A ready bot retains its writer and revokes command permission separately.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use daruda_config::remote::ChannelKind;
use daruda_store::inbox::{ChannelKey, InboxSeed, InboxStore};

use super::super::transport::Credentials;

pub(crate) struct BotSession {
    pub credentials: Arc<Credentials>,
    pub inbox: Arc<InboxStore>,
    cancelled: Arc<AtomicBool>,
    revoked: AtomicBool,
}

impl BotSession {
    pub(crate) fn new(
        credentials: Arc<Credentials>,
        inbox: Arc<InboxStore>,
        cancelled: Arc<AtomicBool>,
    ) -> Self {
        Self {
            credentials,
            inbox,
            cancelled,
            revoked: AtomicBool::new(false),
        }
    }

    pub(crate) fn is_live(&self) -> bool {
        !self.cancelled.load(Ordering::Acquire) && !self.revoked.load(Ordering::Acquire)
    }

    pub(crate) fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }
}

pub(super) struct SessionOwner(pub Arc<BotSession>);

impl Drop for SessionOwner {
    fn drop(&mut self) {
        self.0.revoke();
    }
}

pub(crate) fn channel_key(kind: ChannelKind) -> ChannelKey {
    ChannelKey::new(match kind {
        ChannelKind::Slack => "slack",
        ChannelKind::Discord => "discord",
        ChannelKind::Telegram => "telegram",
    })
}

/// The history a new writer for `kind`'s bot `bot` starts from, when it must
/// be read before the bot's claim: Telegram attributes the legacy bridge's
/// cursor to the first bot that asks, in a journal the claim does not guard,
/// exactly as the legacy bridge does. `None` when the history is imported
/// inside the open instead, under the claim.
pub(crate) fn pre_claim_seed(
    kind: ChannelKind,
    data: &std::path::Path,
    bot: &str,
) -> std::io::Result<Option<InboxSeed>> {
    match kind {
        ChannelKind::Slack | ChannelKind::Discord => Ok(None),
        ChannelKind::Telegram => daruda_store::inbox::migrate::telegram_for_bot(
            data,
            &super::super::lock::digest_of(bot),
            env!("CARGO_PKG_VERSION"),
        )
        .map(Some),
    }
}

#[cfg(test)]
mod tests;
