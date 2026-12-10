//! Profile-scoped credential policy over a native storage backend.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(target_os = "macos")]
use macos as backend;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
use unsupported as backend;
#[cfg(windows)]
use windows as backend;

use daruda_config::remote::ChannelKind;

/// Accounts a channel's credentials are stored under, inside its
/// [`channel_service`].
pub const BOT_TOKEN: &str = "bot_token";
pub const APP_TOKEN: &str = "app_token";

/// Where the standalone Telegram bridge keeps its bot token. Builds before
/// the merge still read it, so it is only ever read from here.
pub(crate) const LEGACY_TELEGRAM_SERVICE: &str = "daruda-telegram-bot";
pub(crate) const LEGACY_TELEGRAM_ACCOUNT: &str = "token";
/// Marks a Telegram channel whose token the person removed, so the legacy
/// token is not carried forward again behind their back.
const LEGACY_DECLINED: &str = "legacy_token_declined";

pub fn service(base: &str) -> String {
    match daruda_store::persistence::profile_suffix() {
        Some(profile) => format!("{base}-{profile}"),
        None => base.to_owned(),
    }
}

pub fn channel_service(id: &str) -> String {
    service(&format!("daruda-remote-{id}"))
}

/// Tests and captures never reach the credential store: both run against
/// state that is not the user's to sign in with.
pub fn read(service: &str, account: &str) -> Option<String> {
    if crate::startup::offline_sources() {
        return None;
    }
    match backend::read(service, account) {
        Ok(secret) => secret,
        Err(error) => {
            crate::platform::report_error("credentials.read", "Credential read failed", &error);
            None
        }
    }
}

pub fn write(service: &str, account: &str, value: &str) -> std::io::Result<()> {
    if crate::startup::offline_sources() {
        return Err(std::io::Error::other(
            "Credential writes are disabled in tests and captures",
        ));
    }
    backend::write(service, account, value)
}

pub fn delete(service: &str, account: &str) -> std::io::Result<()> {
    if crate::startup::offline_sources() {
        return Err(std::io::Error::other(
            "Credential deletes are disabled in tests and captures",
        ));
    }
    backend::delete(service, account)
}

/// The credential store as the token policy below sees it, so the policy can
/// be tested against an in-memory store.
trait Store {
    fn read(&self, service: &str, account: &str) -> Option<String>;
    fn write(&self, service: &str, account: &str, value: &str) -> std::io::Result<()>;
    fn delete(&self, service: &str, account: &str) -> std::io::Result<()>;
}

struct Native;

impl Store for Native {
    fn read(&self, service: &str, account: &str) -> Option<String> {
        read(service, account)
    }

    fn write(&self, service: &str, account: &str, value: &str) -> std::io::Result<()> {
        write(service, account, value)
    }

    fn delete(&self, service: &str, account: &str) -> std::io::Result<()> {
        delete(service, account)
    }
}

/// Where a channel's bot token was found.
#[derive(Debug, PartialEq, Eq)]
enum BotToken {
    Channel(String),
    /// Only the legacy Telegram bridge's entry holds one.
    Legacy(String),
    Missing,
}

fn lookup(store: &impl Store, kind: ChannelKind, id: &str) -> BotToken {
    let channel = channel_service(id);
    if let Some(token) = store.read(&channel, BOT_TOKEN) {
        return BotToken::Channel(token);
    }
    if kind != ChannelKind::Telegram || store.read(&channel, LEGACY_DECLINED).is_some() {
        return BotToken::Missing;
    }
    store
        .read(&service(LEGACY_TELEGRAM_SERVICE), LEGACY_TELEGRAM_ACCOUNT)
        .map_or(BotToken::Missing, BotToken::Legacy)
}

/// Whether a token would be served, without carrying a legacy one forward:
/// Settings only labels the field.
pub fn has_bot_token(kind: ChannelKind, id: &str) -> bool {
    lookup(&Native, kind, id) != BotToken::Missing
}

/// The token a channel connects with. A Telegram channel with none of its own
/// uses the legacy bridge's token and copies it to the channel's entry; the
/// legacy entry stays, since an older build on this profile still reads it.
pub fn bot_token(kind: ChannelKind, id: &str) -> Option<String> {
    bot_token_in(&Native, kind, id)
}

fn bot_token_in(store: &impl Store, kind: ChannelKind, id: &str) -> Option<String> {
    match lookup(store, kind, id) {
        BotToken::Channel(token) => Some(token),
        BotToken::Legacy(token) => {
            // A failed copy still connects; the next read tries again.
            if let Err(error) = store.write(&channel_service(id), BOT_TOKEN, &token) {
                crate::platform::report_error(
                    "credentials.legacy_copy",
                    "Copying the Telegram bot token failed",
                    &error,
                );
            }
            Some(token)
        }
        BotToken::Missing => None,
    }
}

/// Remove a channel's bot token. A Telegram channel first records the removal,
/// so the legacy token it could fall back to stays unused; with only that
/// legacy token present there is no entry of its own to delete.
pub fn remove_bot_token(kind: ChannelKind, id: &str) -> std::io::Result<()> {
    remove_bot_token_in(&Native, kind, id)
}

fn remove_bot_token_in(store: &impl Store, kind: ChannelKind, id: &str) -> std::io::Result<()> {
    let channel = channel_service(id);
    if kind == ChannelKind::Telegram {
        store.write(&channel, LEGACY_DECLINED, "1")?;
        if store.read(&channel, BOT_TOKEN).is_none() {
            return Ok(());
        }
    }
    store.delete(&channel, BOT_TOKEN)
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn normalize(bytes: &[u8]) -> Option<String> {
    let value = std::str::from_utf8(bytes).ok()?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn status_result(status: std::process::ExitStatus, operation: &str) -> std::io::Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "OS credential store rejected the {operation}"
        )))
    }
}

#[cfg(test)]
mod tests;
