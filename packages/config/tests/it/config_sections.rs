//! Public API tests for config sections.

use daruda_config::*;

// ---- Project layer (resolve / round-trip) ----

#[test]
fn resolve_with_empty_project_returns_user_unchanged() {
    let user = Config::default();
    let project = ProjectConfig::default();
    let effective = user.clone().resolve(&project);
    assert_eq!(effective.shell.program, user.shell.program);
    assert_eq!(
        effective.shell.close_pane_on_exit,
        user.shell.close_pane_on_exit
    );
    assert_eq!(effective.font.terminal.size, user.font.terminal.size);
}

#[test]
fn resolve_overrides_shell_section_only() {
    let mut user = Config::default();
    user.font.terminal.size = 17.0;
    user.shell.program = Some("/bin/bash".into());

    let project_shell = ShellConfig {
        program: Some("/usr/local/bin/zsh".into()),
        close_pane_on_exit: false,
        natural_text_editing: true,
        restore_output: false,
    };
    let project = ProjectConfig {
        shell: Some(project_shell),
    };

    let effective = user.clone().resolve(&project);
    // Shell entirely replaced (section-level override).
    assert_eq!(
        effective.shell.program.as_deref(),
        Some("/usr/local/bin/zsh")
    );
    assert!(!effective.shell.close_pane_on_exit);
    // Other sections unchanged.
    assert_eq!(effective.font.terminal.size, 17.0);
}

#[test]
fn resolve_section_replace_drops_user_subkeys() {
    // `resolve` is wholesale section replacement — when project sets
    // `[shell]`, every field in the user shell section is dropped,
    // including ones the project file omits. The user opts in to this
    // by adding `[shell]` to the project config at all.
    let mut user = Config::default();
    user.shell.program = Some("/bin/bash".into());
    user.shell.close_pane_on_exit = false;

    let project = ProjectConfig {
        shell: Some(ShellConfig::default()),
    };
    let effective = user.resolve(&project);
    assert!(effective.shell.program.is_none());
    assert!(effective.shell.close_pane_on_exit);
}

// ---- legacy [telegram] table ----

/// `only_when_away` of the Telegram channel a legacy `[telegram]` table seeds.
fn legacy_only_when_away(cfg: &Config) -> bool {
    cfg.remote
        .channels
        .iter()
        .find(|channel| channel.kind == remote::ChannelKind::Telegram)
        .expect("the legacy table seeds a Telegram channel")
        .only_when_away
}

#[test]
fn settings_patch_round_trips_presence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");

    apply_settings_patch_to(&SettingsPatch::PresenceGraceSecs(30), &path).unwrap();
    apply_settings_patch_to(&SettingsPatch::PresenceIdleSecs(5), &path).unwrap();

    let reloaded = Config::load_from(&path);
    assert_eq!(reloaded.presence.away_grace_secs, 30);
    assert_eq!(reloaded.presence.away_idle_secs, 5);

    apply_settings_patch_to(&SettingsPatch::PresenceGraceSecs(0), &path).unwrap();
    assert_eq!(Config::load_from(&path).presence.away_grace_secs, 0);
}

/// `[telegram]` is a migration source only: a save never creates it, and an
/// existing one is left exactly as written. The one exception is a presence
/// save, which moves the retired timing key its field replaces into
/// `[presence]` so the old spelling cannot undo it.
#[test]
fn saves_leave_the_legacy_telegram_table_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    for patch in [
        SettingsPatch::ShellClosePaneOnExit(false),
        SettingsPatch::PresenceIdleSecs(90),
        SettingsPatch::PresenceGraceSecs(15),
        SettingsPatch::RemoteChannels(Vec::new()),
    ] {
        apply_settings_patch_to(&patch, &path).unwrap();
    }
    let doc: toml_edit::DocumentMut = std::fs::read_to_string(&path).unwrap().parse().unwrap();
    assert!(!doc.contains_key("telegram"), "a save created it:\n{doc}");

    let legacy = "enabled = true\nauthorized_chat_id = 7\ndefer_while_active = true\nactive_idle_secs = 60\naway_grace_secs = 15\n";
    std::fs::write(&path, format!("[telegram]\n{legacy}")).unwrap();
    let telegram_table = |path: &std::path::Path| {
        let doc: toml_edit::DocumentMut = std::fs::read_to_string(path).unwrap().parse().unwrap();
        doc["telegram"]
            .as_table()
            .expect("[telegram] table")
            .to_string()
    };

    apply_settings_patch_to(&SettingsPatch::ShellClosePaneOnExit(false), &path).unwrap();
    // Persisting the channel the table seeded writes `[remote]` beside it.
    let channels = Config::load_from(&path).remote.channels;
    assert_eq!(channels.len(), 1);
    apply_settings_patch_to(&SettingsPatch::RemoteChannels(channels), &path).unwrap();
    assert_eq!(telegram_table(&path), legacy);

    apply_settings_patch_to(&SettingsPatch::PresenceIdleSecs(90), &path).unwrap();
    assert_eq!(
        telegram_table(&path),
        legacy.replace("active_idle_secs = 60\n", "")
    );
    let reloaded = Config::load_from(&path);
    assert_eq!(reloaded.presence.away_idle_secs, 90);
    assert_eq!(reloaded.presence.away_grace_secs, 15);
}

/// The retired keys must be *migrated*, not merely stripped: they stop having
/// any effect at load (`#[serde(default)]` ignores unknown fields), so a
/// write-time removal alone would silently reset a customized install.
#[test]
fn loading_migrates_the_retired_telegram_timing_keys_into_their_new_homes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "[telegram]\nenabled = true\ndefer_while_active = false\nactive_idle_secs = 90\naway_grace_secs = 30\n",
    )
    .unwrap();

    let cfg = Config::load_from(&path);
    assert!(
        !legacy_only_when_away(&cfg),
        "defer_while_active = false meant send-always"
    );
    assert_eq!(cfg.presence.away_grace_secs, 30);
    assert_eq!(cfg.presence.away_idle_secs, 90);

    // Saving both keys keeps the migrated values in their new homes.
    apply_settings_patch_to(
        &SettingsPatch::PresenceGraceSecs(cfg.presence.away_grace_secs),
        &path,
    )
    .unwrap();
    apply_settings_patch_to(
        &SettingsPatch::PresenceIdleSecs(cfg.presence.away_idle_secs),
        &path,
    )
    .unwrap();
    let reloaded = Config::load_from(&path);
    assert!(!legacy_only_when_away(&reloaded));
    assert_eq!(reloaded.presence.away_grace_secs, 30);
    assert_eq!(reloaded.presence.away_idle_secs, 90);
}

/// A config that states both spellings keeps the new one — the retired key
/// must not override a setting the user wrote in its current form.
#[test]
fn a_new_presence_key_outranks_the_retired_telegram_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "[telegram]\nonly_when_away = true\naway_grace_secs = 30\n[presence]\naway_grace_secs = 45\n",
    )
    .unwrap();

    let cfg = Config::load_from(&path);
    assert_eq!(cfg.presence.away_grace_secs, 45);
    assert!(legacy_only_when_away(&cfg));
}

#[test]
fn explicit_presence_defaults_outrank_legacy_telegram_keys_across_save_paths() {
    for source in [
        "[telegram]\nenabled = true\nonly_when_away = true\ndefer_while_active = false\nactive_idle_secs = 90\naway_grace_secs = 30\n[presence]\naway_grace_secs = 10\naway_idle_secs = 30\n",
        "telegram = { enabled = true, only_when_away = true, defer_while_active = false, active_idle_secs = 90, away_grace_secs = 30 }\npresence = { away_grace_secs = 10, away_idle_secs = 30 }\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, source).unwrap();
        let assert_defaults = |cfg: &Config| {
            assert!(legacy_only_when_away(cfg));
            assert_eq!(cfg.presence.away_grace_secs, 10);
            assert_eq!(cfg.presence.away_idle_secs, 30);
        };

        assert_defaults(&Config::load_from(&path));
        let patched = apply_settings_patch_to(&SettingsPatch::ShellClosePaneOnExit(false), &path)
            .expect("incremental settings save");
        assert!(!patched.shell.close_pane_on_exit);
        assert_defaults(&patched);
        assert_defaults(&Config::load_from(&path));

        apply_settings_patch_to(
            &SettingsPatch::PresenceGraceSecs(patched.presence.away_grace_secs),
            &path,
        )
        .expect("presence save");
        assert_defaults(&Config::load_from(&path));
    }
}

#[test]
fn partial_presence_migration_fills_only_missing_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "[telegram]\ndefer_while_active = false\nactive_idle_secs = 90\naway_grace_secs = 30\n[presence]\naway_idle_secs = 60\n",
    )
    .unwrap();

    let cfg = Config::load_from(&path);
    assert!(!legacy_only_when_away(&cfg));
    assert_eq!(cfg.presence.away_grace_secs, 30);
    assert_eq!(cfg.presence.away_idle_secs, 60);
    assert_eq!(cfg.presence.away_idle_foreground_secs, 180);
}

// ---- general.language round-trip ----

#[test]
fn settings_patch_round_trips_language() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");

    apply_settings_patch_to(&SettingsPatch::GeneralLanguage("ko".to_owned()), &path).unwrap();

    let reloaded = Config::load_from(&path);
    assert_eq!(reloaded.general.language, "ko");
}

#[test]
fn settings_patch_round_trips_preferred_editor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");

    apply_settings_patch_to(&SettingsPatch::PreferredEditor("vscode".to_owned()), &path).unwrap();

    let reloaded = Config::load_from(&path);
    assert_eq!(reloaded.editor.preferred, "vscode");
}

#[test]
fn config_load_missing_general_defaults_to_auto() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    // Write a config that has no [general] section.
    std::fs::write(&path, "[font]\nsize = 14.0\n").unwrap();
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.general.language, "auto");
}

// ---- session host registry ----

/// Unlike `agents`, an absent/empty catalog is a valid steady state — no
/// non-empty seed. Covers both a totally empty document and a config that
/// sets unrelated sections but never mentions `session_hosts`.
#[test]
fn missing_session_hosts_defaults_to_an_empty_catalog() {
    let cfg: Config = toml::from_str("").unwrap();
    assert!(cfg.session_hosts.is_empty());
    assert!(cfg.session_host_tombstones.is_empty());

    let cfg: Config = toml::from_str("[font]\nsize = 14.0\n").unwrap();
    assert!(cfg.session_hosts.is_empty());
    assert!(cfg.session_host_tombstones.is_empty());

    assert!(Config::default().session_hosts.is_empty());
    assert!(Config::default().session_host_tombstones.is_empty());
}

#[test]
fn session_hosts_and_tombstones_round_trip_through_config_toml() {
    use daruda_store::project::SessionHostId;

    let cfg = Config {
        session_hosts: vec![
            SessionHostEntry {
                id: SessionHostId::new(),
                label: "Build box".to_string(),
                kind: SessionHostKind::Ssh {
                    target: "vm-work".to_string(),
                },
            },
            SessionHostEntry {
                id: SessionHostId::new(),
                label: "Dev container".to_string(),
                kind: SessionHostKind::Docker {
                    container: "dev-1".to_string(),
                },
            },
        ],
        session_host_tombstones: vec![SessionHostTombstone {
            old_id: SessionHostId::new(),
            kind: SessionHostKind::Ssh {
                target: "old-box".to_string(),
            },
            value: "old-box".to_string(),
            removed_at: 1_700_000_000,
            redirected_to: None,
        }],
        ..Config::default()
    };
    let toml_str = toml::to_string(&cfg).expect("serialize");
    let back: Config = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(back.session_hosts, cfg.session_hosts, "{toml_str}");
    assert_eq!(
        back.session_host_tombstones, cfg.session_host_tombstones,
        "{toml_str}"
    );
}
