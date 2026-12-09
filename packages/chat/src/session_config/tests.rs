use super::*;
use daruda_acp::SessionModeView;

fn mode(id: &str, name: &str) -> SessionModeView {
    SessionModeView {
        id: id.to_string(),
        name: name.to_string(),
        description: None,
    }
}

fn option(id: &str, current: &str) -> ConfigOptionView {
    ConfigOptionView {
        id: id.to_string(),
        name: id.to_string(),
        description: None,
        category: daruda_acp::ConfigOptionCategoryView::Model,
        kind: ConfigOptionKindView::Select {
            current_value: current.to_string(),
            options: Vec::new(),
        },
    }
}

#[test]
fn a_slash_command_is_found_only_by_its_advertised_name() {
    let config = SessionConfig {
        available_commands: vec![SlashCommand {
            name: "compact".to_string(),
            description: String::new(),
            input: daruda_acp::SlashCommandInput::NoInput,
        }],
        ..SessionConfig::default()
    };
    assert!(config.slash_command("compact").is_some());
    assert!(config.slash_command("review").is_none());
    assert_eq!(config.available_commands().len(), 1);
}

/// A boolean-kind option fixture — what an agent sends once the host
/// advertises `session.configOptions.boolean`.
fn bool_option(id: &str, current: bool) -> ConfigOptionView {
    ConfigOptionView {
        id: id.to_string(),
        name: id.to_string(),
        description: None,
        category: daruda_acp::ConfigOptionCategoryView::ModelConfig,
        kind: ConfigOptionKindView::Boolean {
            current_value: current,
        },
    }
}

/// The select current value of `opt`, for assertions.
fn current_of(opt: &ConfigOptionView) -> &str {
    match &opt.kind {
        ConfigOptionKindView::Select { current_value, .. } => current_value,
        other => panic!("expected a select kind, got {other:?}"),
    }
}

fn with_modes(current: &str, available: Vec<SessionModeView>) -> SessionConfig {
    SessionConfig {
        modes: Some(ModeStateView {
            available,
            current: current.to_string(),
        }),
        ..SessionConfig::default()
    }
}

#[test]
fn a_modeless_agent_has_no_mode_derivations() {
    let config = SessionConfig::default();
    assert!(config.mode_for_chip().is_none());
    assert_eq!(config.current_mode_id(), None);
    assert_eq!(config.current_mode_name(), None);
    assert_eq!(config.next_mode_id(), None);
}

#[test]
fn an_empty_mode_list_hides_the_chip() {
    let config = with_modes("default", Vec::new());
    assert!(
        config.mode_for_chip().is_none(),
        "an empty selector can't be rendered or cycled"
    );
    assert_eq!(
        config.current_mode_id(),
        Some("default"),
        "the session is still in a mode even with nothing to pick from"
    );
}

#[test]
fn mode_name_resolves_through_the_advertised_list() {
    let config = with_modes(
        "plan",
        vec![mode("default", "Manual"), mode("plan", "Plan")],
    );
    assert_eq!(config.current_mode_name(), Some("Plan"));
    assert!(config.mode_for_chip().is_some());
}

#[test]
fn a_current_mode_ahead_of_the_list_has_no_name_yet() {
    // `ModeChanged` can report a mode id before the matching list lands.
    let config = with_modes("auto", vec![mode("default", "Manual")]);
    assert_eq!(config.current_mode_id(), Some("auto"));
    assert_eq!(config.current_mode_name(), None);
}

#[test]
fn optimistic_writes_touch_only_the_named_entry() {
    let mut config = with_modes(
        "default",
        vec![mode("default", "Manual"), mode("plan", "Plan")],
    );
    config.config_options = vec![option("model", "sonnet"), option("effort", "high")];

    config.set_current_mode_optimistically("plan".to_string());
    config.set_option_value_optimistically("model", &ConfigValueView::Id("opus".into()));
    config.set_option_value_optimistically("nonexistent", &ConfigValueView::Id("x".into()));

    assert_eq!(config.current_mode_id(), Some("plan"));
    assert_eq!(current_of(&config.config_options[0]), "opus");
    assert_eq!(
        current_of(&config.config_options[1]),
        "high",
        "an unrelated option is untouched"
    );
}

#[test]
fn chip_filter_hides_options_by_exact_description_match() {
    let mut hidden_opt = bool_option("fast", false);
    hidden_opt.description = Some("Faster responses on supported models".to_string());
    // Same option id, but the adapter appended an unavailability reason —
    // a different description, so it must survive the exact match.
    let mut reasoned_opt = bool_option("fast", false);
    reasoned_opt.description =
        Some("Faster responses on supported models — not available on the free plan".to_string());
    let no_desc_opt = option("model", "sonnet"); // fixture leaves description None
    let config = SessionConfig {
        config_options: vec![hidden_opt, reasoned_opt, no_desc_opt],
        ..Default::default()
    };

    let hidden = vec!["Faster responses on supported models".to_string()];
    let visible = config.config_options_for_chips(&hidden);
    assert_eq!(
        visible
            .iter()
            .map(|o| o.description.clone())
            .collect::<Vec<_>>(),
        vec![
            Some(
                "Faster responses on supported models — not available on the free plan".to_string()
            ),
            None,
        ],
        "only the exact-description match is hidden"
    );

    // An empty hide list is the default: everything passes through.
    assert_eq!(config.config_options_for_chips(&[]).len(), 3);
}

#[test]
fn optimistic_boolean_write_updates_and_rejects_a_mismatched_shape() {
    let mut config = SessionConfig {
        config_options: vec![bool_option("fast", false)],
        ..Default::default()
    };

    config.set_option_value_optimistically("fast", &ConfigValueView::Bool(true));
    assert_eq!(
        config.config_options[0].kind,
        ConfigOptionKindView::Boolean {
            current_value: true
        }
    );

    // A select-shaped value for a boolean option is dropped, not coerced —
    // the agent would reject it, so showing it would leave the chip lying.
    config.set_option_value_optimistically("fast", &ConfigValueView::Id("on".into()));
    assert_eq!(
        config.config_options[0].kind,
        ConfigOptionKindView::Boolean {
            current_value: true
        },
        "a mismatched value shape must not move the toggle"
    );
}

#[test]
fn optimistic_mode_write_is_a_noop_for_a_modeless_agent() {
    let mut config = SessionConfig::default();
    config.set_current_mode_optimistically("plan".to_string());
    assert_eq!(config.current_mode_id(), None);
}
