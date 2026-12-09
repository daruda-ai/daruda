//! The legacy `[telegram]` table, read only to seed a Telegram remote channel
//! (`remote::RemoteConfig::adopt_legacy_telegram`). Saves never rewrite it;
//! they only remove the timing keys that moved to `[presence]`, so older
//! builds still find the rest as the user left it.

use serde::Deserialize;

/// What the retired Telegram bridge stored in `[telegram]`. The bot token was
/// never here; it lives in the OS credential store.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub(crate) struct LegacyTelegramConfig {
    pub(crate) enabled: bool,
    /// The paired chat, which becomes the channel's recipient.
    pub(crate) authorized_chat_id: Option<i64>,
    pub(crate) only_when_away: bool,
}

impl Default for LegacyTelegramConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            authorized_chat_id: None,
            only_when_away: true,
        }
    }
}

/// The `[telegram]` table of a config document as a load would read it, or
/// `None` when it is absent or unreadable.
pub(crate) fn legacy_in_document(doc: &toml_edit::DocumentMut) -> Option<LegacyTelegramConfig> {
    let mut document = toml::from_str::<toml::Table>(&doc.to_string()).ok()?;
    migrate_legacy_timing(&mut document);
    document.remove("telegram")?.try_into().ok()
}

/// Migrate before defaults erase whether a new key was explicitly stated.
/// `active_idle_secs` contributes only its idle threshold; its delivery
/// quiet window has no successor.
pub(crate) fn migrate_legacy_timing(document: &mut toml::Table) {
    for (legacy, section, key) in [
        ("defer_while_active", "telegram", "only_when_away"),
        ("active_idle_secs", "presence", "away_idle_secs"),
        ("away_grace_secs", "presence", "away_grace_secs"),
    ] {
        let value = document
            .get_mut("telegram")
            .and_then(toml::Value::as_table_mut)
            .and_then(|telegram| telegram.remove(legacy));
        if let Some(value) = value
            && let Some(target) = document
                .entry(section)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
        {
            target.entry(key).or_insert(value);
        }
    }
}
