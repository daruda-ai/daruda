//! Public API tests for remote.

use daruda_config::remote::*;

/// Plain deserialization does not migrate; the load paths do (see
/// `legacy_telegram_table_becomes_one_channel`).
#[test]
fn legacy_config_leaves_new_channels_inert() {
    let cfg: daruda_config::Config =
        toml::from_str("[telegram]\nenabled = true\nauthorized_chat_id = 42\n").unwrap();
    assert!(cfg.remote.channels.is_empty());
}

#[test]
fn round_trip_preserves_opaque_ids_and_explicit_presence_setting() {
    let source = "[[channels]]\nid = 'work'\nkind = 'slack'\nenabled = true\nonly_when_away = false\n[channels.recipient]\nuser_id = 'U1'\nconversation_id = 'D1'\nscope_id = 'T1'\n";
    let cfg: RemoteConfig = toml::from_str(source).unwrap();
    assert!(cfg.validate().is_ok());
    assert!(!cfg.channels[0].only_when_away);
    assert_eq!(
        toml::from_str::<RemoteConfig>(&toml::to_string(&cfg).unwrap()).unwrap(),
        cfg
    );
    let mut wrong = cfg.channels[0].recipient.clone().unwrap();
    wrong.user_id = "U2".into();
    assert!(!cfg.channels[0].accepts(&wrong));
    wrong = cfg.channels[0].recipient.clone().unwrap();
    wrong.scope_id = "T2".into();
    assert!(!cfg.channels[0].accepts(&wrong));
}

#[test]
fn duplicate_ids_and_invalid_credential_keys_are_rejected() {
    let channel = ChannelConfig::new("work".into(), ChannelKind::Slack);
    assert!(
        RemoteConfig {
            channels: vec![channel.clone(), channel]
        }
        .validate()
        .is_err()
    );
    let invalid = ChannelConfig::new("../token".into(), ChannelKind::Discord);
    assert!(
        RemoteConfig {
            channels: vec![invalid]
        }
        .validate()
        .is_err()
    );
}

/// Opening the app's page names a person but no conversation: only the
/// paired person on an enabled channel is accepted, in any conversation.
#[test]
fn a_person_is_accepted_by_user_and_scope_alone() {
    let mut channel = ChannelConfig::new("work".into(), ChannelKind::Slack);
    channel.recipient = Some(RemoteRecipient {
        user_id: "U1".into(),
        conversation_id: "D1".into(),
        scope_id: "T1".into(),
        conversation_kind: ConversationKind::Unknown,
    });
    assert!(!channel.accepts_person("U1", "T1"), "a disabled channel");
    channel.enabled = true;
    let cases = [
        ("U1", "T1", true, "the paired person"),
        ("U2", "T1", false, "another member of the team"),
        ("U1", "T2", false, "the same id in another team"),
    ];
    for (user, scope, want, label) in cases {
        assert_eq!(channel.accepts_person(user, scope), want, "{label}");
    }
    channel.recipient = None;
    assert!(!channel.accepts_person("U1", "T1"), "an unpaired channel");
}

#[test]
fn validate_scopes_and_telegram_count() {
    let paired = |id: &str, kind, scope: &str| {
        let mut channel = ChannelConfig::new(id.into(), kind);
        channel.recipient = Some(RemoteRecipient {
            user_id: "42".into(),
            conversation_id: "42".into(),
            scope_id: scope.into(),
            conversation_kind: ConversationKind::Unknown,
        });
        channel
    };
    let cases = [
        (
            vec![paired("tg", ChannelKind::Telegram, "")],
            true,
            "a Telegram chat id alone names the party",
        ),
        (
            vec![paired("dm", ChannelKind::Discord, "")],
            true,
            "a Discord direct message has no guild",
        ),
        (
            vec![paired("work", ChannelKind::Slack, "")],
            false,
            "a Slack recipient needs its team",
        ),
        (
            vec![
                ChannelConfig::new("tg-a".into(), ChannelKind::Telegram),
                ChannelConfig::new("tg-b".into(), ChannelKind::Telegram),
            ],
            false,
            "a second Telegram channel",
        ),
        (
            vec![
                ChannelConfig::new("tg".into(), ChannelKind::Telegram),
                ChannelConfig::new("work".into(), ChannelKind::Slack),
            ],
            true,
            "one Telegram channel beside another kind",
        ),
    ];
    for (channels, ok, label) in cases {
        assert_eq!(RemoteConfig { channels }.validate().is_ok(), ok, "{label}");
    }
}

fn load(text: &str) -> daruda_config::Config {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, text).unwrap();
    daruda_config::Config::load_from(&path)
}

fn telegram_channels(config: &daruda_config::Config) -> Vec<&ChannelConfig> {
    config
        .remote
        .channels
        .iter()
        .filter(|channel| channel.kind == ChannelKind::Telegram)
        .collect()
}

#[test]
fn legacy_telegram_table_becomes_one_channel() {
    let chat = |id: &str| RemoteRecipient {
        user_id: id.into(),
        conversation_id: id.into(),
        scope_id: String::new(),
        conversation_kind: ConversationKind::Unknown,
    };
    let channel = |id: &str, enabled, only_when_away, recipient| ChannelConfig {
        id: id.into(),
        kind: ChannelKind::Telegram,
        enabled,
        only_when_away,
        recipient,
    };
    let existing = "[[remote.channels]]\nid = 'phone'\nkind = 'telegram'\nenabled = false\n";
    let cases: [(String, Vec<ChannelConfig>, &str); 6] = [
        (
            "[telegram]\nenabled = true\nauthorized_chat_id = -100123\nonly_when_away = false\n"
                .into(),
            vec![channel("telegram-main", true, false, Some(chat("-100123")))],
            "a paired chat carries over as the recipient",
        ),
        (
            "[telegram]\nenabled = true\n".into(),
            vec![channel("telegram-main", true, true, None)],
            "an unpaired bridge becomes an unpaired channel",
        ),
        (
            "[telegram]\ndefer_while_active = false\n".into(),
            vec![channel("telegram-main", false, false, None)],
            "the legacy timing key migrates first",
        ),
        (
            format!("[telegram]\nenabled = true\nauthorized_chat_id = 42\n{existing}"),
            vec![channel("phone", false, true, None)],
            "an existing Telegram channel wins over the table",
        ),
        (
            "[telegram]\nenabled = true\n[[remote.channels]]\nid = 'telegram-main'\nkind = 'slack'\n"
                .into(),
            vec![channel("telegram-main-2", true, true, None)],
            "a taken seed id is not reused",
        ),
        (
            "[general]\nlanguage = 'en'\n".into(),
            vec![],
            "no legacy table, no channel",
        ),
    ];
    for (text, want, label) in cases {
        let config = load(&text);
        let got: Vec<ChannelConfig> = telegram_channels(&config).into_iter().cloned().collect();
        assert_eq!(got, want, "{label}");
        assert!(config.remote.validate().is_ok(), "{label}");
    }
}

/// Saves keep the migrated channel. While unchanged it stays synthesized
/// from `[telegram]`, even through a channel save, so older builds that
/// reject `kind = "telegram"` can still read the config; once the user
/// changes it, it is written into `[remote]` and later legacy edits no
/// longer reach it.
#[test]
fn migrated_telegram_channel_survives_saves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "[telegram]\nenabled = true\nauthorized_chat_id = 7\n",
    )
    .unwrap();

    let field = daruda_config::SettingsPatch::ShellClosePaneOnExit(false);
    let config = daruda_config::apply_settings_patch_to(&field, &path).unwrap();
    assert_eq!(telegram_channels(&config).len(), 1, "unrelated field save");

    let channels = daruda_config::Config::load_from(&path).remote.channels;
    let config = daruda_config::apply_settings_patch_to(
        &daruda_config::SettingsPatch::RemoteChannels(channels),
        &path,
    )
    .unwrap();
    assert_eq!(
        telegram_channels(&config).len(),
        1,
        "unchanged channel save"
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("kind = \"telegram\""), "{text}");

    let mut channels = config.remote.channels.clone();
    for channel in &mut channels {
        if channel.kind == daruda_config::remote::ChannelKind::Telegram {
            channel.only_when_away = false;
        }
    }
    daruda_config::apply_settings_patch_to(
        &daruda_config::SettingsPatch::RemoteChannels(channels),
        &path,
    )
    .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("kind = \"telegram\""), "{text}");
    assert!(
        text.contains("authorized_chat_id = 7"),
        "legacy table kept: {text}"
    );

    let edited = text.replace("authorized_chat_id = 7", "authorized_chat_id = 8");
    std::fs::write(&path, edited).unwrap();
    let config = daruda_config::Config::load_from(&path);
    let channels = telegram_channels(&config);
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].recipient.as_ref().unwrap().user_id, "7");
}
