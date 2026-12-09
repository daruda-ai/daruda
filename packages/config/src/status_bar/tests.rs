use super::*;

#[test]
fn deserializes_explicit_subset() {
    let toml = r#"visible_items = ["project_branch", "ports"]"#;
    let mut cfg: StatusBarConfig = toml::from_str(toml).unwrap();
    cfg.clamp();
    assert!(cfg.is_visible(StatusBarItem::ProjectBranch));
    assert!(cfg.is_visible(StatusBarItem::Ports));
    assert!(!cfg.is_visible(StatusBarItem::AccountSlot));
}

/// The reason for the inversion. A file written before `Flow` existed
/// cannot have opted out of it, so the migration must not read its
/// absence as a decision — otherwise the segment ships hidden to
/// everyone who already had a config, which is everyone.
#[test]
fn a_legacy_file_does_not_hide_a_segment_it_never_saw() {
    let toml = r#"visible_items = ["project_branch", "account_slot", "ports"]"#;
    let mut cfg: StatusBarConfig = toml::from_str(toml).unwrap();
    cfg.clamp();
    assert!(cfg.is_visible(StatusBarItem::Flow));
    // …while a choice it *could* have made is still honoured.
    assert!(!cfg.is_visible(StatusBarItem::ClaudeUsage));
}

/// Once migrated the legacy list is gone, so a second pass has nothing
/// to fold and cannot undo a hide the user has made since.
#[test]
fn migrating_twice_does_not_resurrect_the_old_list() {
    let toml = r#"visible_items = ["ports"]"#;
    let mut cfg: StatusBarConfig = toml::from_str(toml).unwrap();
    cfg.clamp();
    cfg.toggle(StatusBarItem::Ports);
    cfg.clamp();
    assert!(!cfg.is_visible(StatusBarItem::Ports));
}

#[test]
fn keep_awake_is_listed_and_spelled_in_snake_case() {
    assert!(StatusBarItem::ALL.contains(&StatusBarItem::KeepAwake));
    let cfg = StatusBarConfig {
        hidden_items: vec![StatusBarItem::KeepAwake],
        ..Default::default()
    };
    let serialized = toml::to_string(&cfg).unwrap();
    assert!(serialized.contains("\"keep_awake\""), "{serialized}");
}

/// Like `Flow`, the segment postdates the opt-in list, so a legacy file
/// cannot have chosen to hide it.
#[test]
fn a_legacy_file_shows_keep_awake() {
    let toml = r#"visible_items = ["project_branch", "ports"]"#;
    let mut cfg: StatusBarConfig = toml::from_str(toml).unwrap();
    cfg.clamp();
    assert!(cfg.is_visible(StatusBarItem::KeepAwake));
}

#[test]
fn toggle_shows_a_hidden_item() {
    let mut cfg = StatusBarConfig {
        hidden_items: vec![StatusBarItem::Ports],
        ..Default::default()
    };
    cfg.toggle(StatusBarItem::Ports);
    assert!(cfg.is_visible(StatusBarItem::Ports));
    assert!(cfg.is_visible(StatusBarItem::ProjectBranch));
}

#[test]
fn round_trips_through_toml() {
    let original = StatusBarConfig {
        hidden_items: vec![StatusBarItem::Ports],
        ..Default::default()
    };
    let serialized = toml::to_string(&original).unwrap();
    let back: StatusBarConfig = toml::from_str(&serialized).unwrap();
    assert_eq!(back, original);
}
