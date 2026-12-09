//! Non-secret, per-connection settings for remote control channels.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Slack,
    Discord,
    Telegram,
}

impl ChannelKind {
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Slack => "slack",
            Self::Discord => "discord",
            Self::Telegram => "telegram",
        }
    }
}

/// All three coordinates must match before an inbound event can control the app.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct RemoteRecipient {
    pub user_id: String,
    pub conversation_id: String,
    /// Slack team or Discord guild. Empty for a Discord direct message and
    /// always empty for Telegram, whose chat id alone names the party.
    pub scope_id: String,
    /// Who else reads what daruda posts there. Recorded at pairing; not one
    /// of the coordinates an inbound event must match.
    #[serde(default, skip_serializing_if = "ConversationKind::is_unknown")]
    pub conversation_kind: ConversationKind,
}

impl RemoteRecipient {
    /// Whether `other` names the same person in the same conversation.
    pub fn same_party(&self, other: &RemoteRecipient) -> bool {
        self.user_id == other.user_id
            && self.conversation_id == other.conversation_id
            && self.scope_id == other.scope_id
    }

    /// Whether `user_id` in `scope_id` is the paired person, wherever they
    /// are: an event outside any conversation, such as opening the app's own
    /// page, names no conversation to match.
    pub fn same_person(&self, user_id: &str, scope_id: &str) -> bool {
        self.user_id == user_id && self.scope_id == scope_id
    }
}

/// Who besides the person reads a conversation daruda posts to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    /// A direct message with the bot: only the person.
    Direct,
    /// A channel or group conversation: its other members too.
    Shared,
    /// Paired before daruda recorded which.
    #[default]
    Unknown,
}

impl ConversationKind {
    pub fn is_unknown(&self) -> bool {
        *self == Self::Unknown
    }

    /// The serialized name; `None` for the default, which is left unwritten.
    pub const fn slug(self) -> Option<&'static str> {
        match self {
            Self::Direct => Some("direct"),
            Self::Shared => Some("shared"),
            Self::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ChannelConfig {
    pub id: String,
    pub kind: ChannelKind,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_only_when_away")]
    pub only_when_away: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<RemoteRecipient>,
}

fn default_only_when_away() -> bool {
    true
}

impl ChannelConfig {
    pub fn new(id: String, kind: ChannelKind) -> Self {
        Self {
            id,
            kind,
            enabled: false,
            only_when_away: true,
            recipient: None,
        }
    }

    pub fn accepts(&self, sender: &RemoteRecipient) -> bool {
        self.enabled
            && self
                .recipient
                .as_ref()
                .is_some_and(|recipient| recipient.same_party(sender))
    }

    /// [`Self::accepts`] for an event that names a person but no
    /// conversation.
    pub fn accepts_person(&self, user_id: &str, scope_id: &str) -> bool {
        self.enabled
            && self
                .recipient
                .as_ref()
                .is_some_and(|recipient| recipient.same_person(user_id, scope_id))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct RemoteConfig {
    pub channels: Vec<ChannelConfig>,
}

/// Why a remote channel list was refused. The text is shown in the remote
/// channel settings and logged; each variant names the offending channel id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoteConfigError {
    #[error("Only one Telegram remote channel is supported: {0}")]
    SecondTelegram(String),
    #[error("Remote channel IDs must contain 1-64 ASCII letters, digits, '-' or '_'")]
    InvalidId(String),
    #[error("Duplicate remote channel ID: {0}")]
    DuplicateId(String),
    #[error("Incomplete remote recipient: {0}")]
    IncompleteRecipient(String),
}

impl RemoteConfig {
    /// Duplicate IDs are rejected so two connections cannot share credentials.
    /// At most one Telegram channel: the legacy Telegram inbox history it
    /// inherits can seed only one channel.
    pub fn validate(&self) -> Result<(), RemoteConfigError> {
        let mut ids = std::collections::HashSet::new();
        let mut telegram = false;
        for channel in &self.channels {
            if channel.kind == ChannelKind::Telegram && std::mem::replace(&mut telegram, true) {
                return Err(RemoteConfigError::SecondTelegram(channel.id.clone()));
            }
            if channel.id.is_empty()
                || channel.id.len() > 64
                || !channel
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            {
                return Err(RemoteConfigError::InvalidId(channel.id.clone()));
            }
            if !ids.insert(&channel.id) {
                return Err(RemoteConfigError::DuplicateId(channel.id.clone()));
            }
            if channel.recipient.as_ref().is_some_and(|r| {
                r.user_id.is_empty()
                    || r.conversation_id.is_empty()
                    || (channel.kind == ChannelKind::Slack && r.scope_id.is_empty())
            }) {
                return Err(RemoteConfigError::IncompleteRecipient(channel.id.clone()));
            }
        }
        Ok(())
    }

    /// Carry a legacy `[telegram]` table over as a Telegram channel, unless
    /// one already exists: once written, the channel is the source of truth
    /// and later legacy values are ignored.
    pub(crate) fn adopt_legacy_telegram(&mut self, legacy: &crate::telegram::LegacyTelegramConfig) {
        if self
            .channels
            .iter()
            .any(|channel| channel.kind == ChannelKind::Telegram)
        {
            return;
        }
        // A hand-named channel may already hold the seeded id; a duplicate
        // would fail validation and stop every other channel.
        let base = format!("{}-main", ChannelKind::Telegram.slug());
        let id = std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{base}-{n}")))
            .find(|id| !self.channels.iter().any(|channel| channel.id == *id))
            .expect("an unbounded sequence has an unused id");
        self.channels.push(ChannelConfig {
            id,
            kind: ChannelKind::Telegram,
            enabled: legacy.enabled,
            only_when_away: legacy.only_when_away,
            recipient: legacy.authorized_chat_id.map(|chat| RemoteRecipient {
                user_id: chat.to_string(),
                conversation_id: chat.to_string(),
                scope_id: String::new(),
                conversation_kind: ConversationKind::Unknown,
            }),
        });
    }
}

/// A Telegram channel that the document's `[telegram]` table would
/// synthesize unchanged on the next load is left out: builds before the
/// Telegram channel kind reject the whole config on `kind = "telegram"`, so
/// it is written only once the user has changed it.
pub(crate) fn patch_document(doc: &mut toml_edit::DocumentMut, config: &RemoteConfig) {
    let synthesized = crate::telegram::legacy_in_document(doc).and_then(|legacy| {
        let mut others = RemoteConfig {
            channels: config
                .channels
                .iter()
                .filter(|channel| channel.kind != ChannelKind::Telegram)
                .cloned()
                .collect(),
        };
        others.adopt_legacy_telegram(&legacy);
        others
            .channels
            .into_iter()
            .find(|channel| channel.kind == ChannelKind::Telegram)
    });
    crate::patch_section(doc, "remote", |remote| {
        let mut channels = toml_edit::ArrayOfTables::new();
        for channel in &config.channels {
            if synthesized.as_ref() == Some(channel) {
                continue;
            }
            let mut table = toml_edit::Table::new();
            table["id"] = toml_edit::value(channel.id.clone());
            table["kind"] = toml_edit::value(channel.kind.slug());
            table["enabled"] = toml_edit::value(channel.enabled);
            table["only_when_away"] = toml_edit::value(channel.only_when_away);
            if let Some(recipient) = &channel.recipient {
                let mut target = toml_edit::Table::new();
                target["user_id"] = toml_edit::value(recipient.user_id.clone());
                target["conversation_id"] = toml_edit::value(recipient.conversation_id.clone());
                target["scope_id"] = toml_edit::value(recipient.scope_id.clone());
                if let Some(kind) = recipient.conversation_kind.slug() {
                    target["conversation_kind"] = toml_edit::value(kind);
                }
                table["recipient"] = toml_edit::Item::Table(target);
            }
            channels.push(table);
        }
        remote.insert("channels", toml_edit::Item::ArrayOfTables(channels));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_preserves_other_sections_and_recipient_removal() {
        let mut doc: toml_edit::DocumentMut =
            "# keep\n[telegram]\nenabled = true\nauthorized_chat_id = 42\n[remote]\nextra = 7\n"
                .parse()
                .unwrap();
        let mut config = RemoteConfig {
            channels: vec![ChannelConfig::new("work".into(), ChannelKind::Slack)],
        };
        config.channels[0].recipient = Some(RemoteRecipient {
            user_id: "U1".into(),
            conversation_id: "D1".into(),
            scope_id: "T1".into(),
            conversation_kind: ConversationKind::Shared,
        });
        patch_document(&mut doc, &config);
        let round_trip: crate::Config = toml::from_str(&doc.to_string()).unwrap();
        assert_eq!(round_trip.remote, config);
        assert!(doc.to_string().contains("authorized_chat_id = 42"));
        assert!(doc.to_string().contains("extra = 7"));
        config.channels[0].recipient = None;
        patch_document(&mut doc, &config);
        assert!(!doc.to_string().contains("user_id"));
    }

    /// An older build rejects the whole config on `kind = "telegram"`, so a
    /// channel the `[telegram]` table re-creates unchanged is never written;
    /// once the user changes it, it is.
    #[test]
    fn a_telegram_channel_is_written_only_once_it_differs_from_the_legacy_table() {
        let text = "[telegram]\nenabled = true\nauthorized_chat_id = 42\n";
        let mut doc: toml_edit::DocumentMut = text.parse().unwrap();
        let mut config = crate::config_file::deserialize_config(text).unwrap().remote;
        config
            .channels
            .push(ChannelConfig::new("work".into(), ChannelKind::Slack));
        patch_document(&mut doc, &config);
        assert!(!doc.to_string().contains("kind = \"telegram\""), "{doc}");
        let reloaded = crate::config_file::deserialize_config(&doc.to_string()).unwrap();
        let mut expected = config.clone();
        expected.channels.sort_by(|a, b| a.id.cmp(&b.id));
        let mut actual = reloaded.remote;
        actual.channels.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(actual, expected);

        let telegram = config
            .channels
            .iter_mut()
            .find(|channel| channel.kind == ChannelKind::Telegram)
            .unwrap();
        telegram.only_when_away = false;
        patch_document(&mut doc, &config);
        assert!(doc.to_string().contains("kind = \"telegram\""), "{doc}");
        let reloaded = crate::config_file::deserialize_config(&doc.to_string()).unwrap();
        assert!(
            reloaded
                .remote
                .channels
                .iter()
                .any(|channel| channel.kind == ChannelKind::Telegram && !channel.only_when_away)
        );
    }

    /// Who else reads a conversation is told to the person, not checked: a
    /// pairing made before daruda recorded it still accepts its sender, and
    /// a tap, which carries no conversation type, is accepted too.
    #[test]
    fn a_sender_is_accepted_whatever_its_conversation_kind() {
        let mut channel = ChannelConfig::new("work".into(), ChannelKind::Slack);
        channel.enabled = true;
        let party = |conversation_kind| RemoteRecipient {
            user_id: "U1".into(),
            conversation_id: "D1".into(),
            scope_id: "T1".into(),
            conversation_kind,
        };
        channel.recipient = Some(party(ConversationKind::Unknown));
        for kind in [
            ConversationKind::Unknown,
            ConversationKind::Direct,
            ConversationKind::Shared,
        ] {
            assert!(channel.accepts(&party(kind)), "{kind:?}");
        }
        let mut stranger = party(ConversationKind::Unknown);
        stranger.user_id = "U2".into();
        assert!(!channel.accepts(&stranger));
    }
}
