use super::*;
use daruda_config::OrchestratorConfig;

fn config_with(agent: Option<&str>, account: Option<AccountId>) -> Config {
    Config {
        orchestrator: OrchestratorConfig {
            enabled: true,
            agent_id: agent.map(str::to_owned),
            account_id: account,
        },
        ..Config::default()
    }
}

#[test]
fn an_unset_agent_round_trips_through_the_empty_value() {
    let value = agent_select_value(&config_with(None, None));
    assert_eq!(value, UNSET);
    assert_eq!(agent_id_from_select(value.to_string()), None);
}

#[test]
fn a_named_agent_round_trips() {
    let value = agent_select_value(&config_with(Some("codex-acp"), None));
    assert_eq!(
        agent_id_from_select(value.to_string()),
        Some("codex-acp".to_owned())
    );
}

#[test]
fn an_account_round_trips_and_the_system_default_stays_none() {
    let id = AccountId::new();
    let value = account_select_value(&config_with(None, Some(id)));
    assert_eq!(account_id_from_select(&value), Some(id));
    assert_eq!(account_select_value(&config_with(None, None)), UNSET);
    assert_eq!(account_id_from_select(UNSET), None);
}

#[test]
fn a_value_that_is_not_an_account_id_reads_as_the_system_default() {
    assert_eq!(account_id_from_select("not-a-uuid"), None);
}

/// The catalog is never empty (`Config::default` seeds it), so the picker
/// always offers the fallback choice plus at least one real agent.
#[test]
fn the_agent_picker_heads_the_catalog_with_the_fallback_choice() {
    let opts = agent_options(&Config::default());
    assert!(opts.len() >= 2);
    assert_eq!(opts[0].value, UNSET);
}

#[test]
fn the_account_picker_offers_the_system_default_even_with_no_accounts() {
    let opts = account_options(&[]);
    assert_eq!(opts.len(), 1);
    assert_eq!(opts[0].value, UNSET);
}
