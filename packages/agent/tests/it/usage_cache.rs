//! Tests for the public `daruda_agent::usage::PerAccountUsage` cache.

use daruda_agent::usage::*;
use daruda_agent::{ActivityStats, FetchError};
use daruda_store::accounts::{
    AccountId, AccountRecipeId, AccountSelection, AccountsState, ManagedAccount,
};
use std::time::Duration;

fn key(recipe: AccountRecipeId, account: AccountSelection) -> UsageKey {
    UsageKey { recipe, account }
}

fn usage(utilization: f32) -> ProviderUsage {
    ProviderUsage::new(
        AccountRecipeId::Claude,
        vec![UsageWindow {
            window: Duration::from_secs(5 * 3600),
            utilization,
            resets_at: None,
            scope: WindowScope::Overall,
        }],
        None,
    )
}

fn managed(id: AccountId) -> ManagedAccount {
    ManagedAccount {
        id,
        recipe: AccountRecipeId::Claude,
        email: None,
        organization: None,
        config_dir: "/acct".into(),
        created_at: 0,
        last_authenticated_at: 0,
    }
}

#[test]
fn an_unpolled_key_reads_as_pending() {
    let cache = PerAccountUsage::default();
    let k = key(AccountRecipeId::Claude, AccountSelection::SystemDefault);
    assert_eq!(cache.usage(k), UsageOutcome::Pending);
    assert!(cache.activity(k).is_none());
}

#[test]
fn advance_usage_reports_only_a_visible_change() {
    let mut cache = PerAccountUsage::default();
    let k = key(AccountRecipeId::Claude, AccountSelection::SystemDefault);
    assert!(cache.advance_usage(k, Ok(usage(10.0))));
    assert!(
        !cache.advance_usage(k, Ok(usage(10.0))),
        "a refetch with the same numbers repaints nothing"
    );
    assert!(cache.advance_usage(k, Ok(usage(20.0))));
    assert!(
        cache.advance_usage(k, Err(FetchError::Http("down".into()))),
        "a failed refresh marks the numbers stale"
    );
    let outcome = cache.usage(k);
    assert!(outcome.is_stale());
    assert_eq!(
        outcome.snapshot().map(|u| u.windows[0].utilization),
        Some(20.0),
        "and keeps the last good numbers on screen"
    );
}

#[test]
fn system_default_keys_of_two_domains_do_not_collide() {
    let mut cache = PerAccountUsage::default();
    let claude = key(AccountRecipeId::Claude, AccountSelection::SystemDefault);
    let codex = key(AccountRecipeId::Codex, AccountSelection::SystemDefault);
    cache.advance_usage(claude, Ok(usage(10.0)));
    assert_eq!(cache.usage(codex), UsageOutcome::Pending);
}

#[test]
fn set_activity_reports_only_a_change() {
    let mut cache = PerAccountUsage::default();
    let k = key(AccountRecipeId::Claude, AccountSelection::SystemDefault);
    assert!(cache.set_activity(k, ActivityStats::default()));
    assert!(!cache.set_activity(k, ActivityStats::default()));
    assert_eq!(cache.activity(k), Some(&ActivityStats::default()));
}

#[test]
fn a_session_title_is_trimmed_replaced_and_cleared() {
    let mut cache = PerAccountUsage::default();
    let k = key(AccountRecipeId::Claude, AccountSelection::SystemDefault);
    assert!(cache.set_session_title(k, "s", Some("  First  ")));
    assert_eq!(cache.session_title(k, "s"), Some("First"));
    assert!(!cache.set_session_title(k, "s", Some("First")));
    assert!(cache.set_session_title(k, "s", Some("Second")));
    assert_eq!(cache.session_titles().len(), 1);
    assert!(
        cache.set_session_title(k, "s", Some("   ")),
        "a blank title clears"
    );
    assert!(cache.session_title(k, "s").is_none());
    assert!(cache.session_titles().is_empty());
}

#[test]
fn retain_known_drops_only_accounts_the_list_no_longer_has() {
    let (kept, dropped) = (AccountId::new(), AccountId::new());
    let state = AccountsState {
        accounts: vec![managed(kept)],
        ..AccountsState::default()
    };
    let mut cache = PerAccountUsage::default();
    let keys = [
        key(AccountRecipeId::Claude, AccountSelection::SystemDefault),
        key(AccountRecipeId::Claude, AccountSelection::Managed(kept)),
        key(AccountRecipeId::Claude, AccountSelection::Managed(dropped)),
    ];
    for k in keys {
        cache.advance_usage(k, Ok(usage(10.0)));
        cache.set_activity(k, ActivityStats::default());
        cache.set_session_title(k, "s", Some("title"));
    }

    cache.retain_known(&state);

    for k in &keys[..2] {
        assert_ne!(cache.usage(*k), UsageOutcome::Pending);
        assert!(cache.activity(*k).is_some());
        assert!(cache.session_title(*k, "s").is_some());
    }
    let gone = keys[2];
    assert_eq!(cache.usage(gone), UsageOutcome::Pending);
    assert!(cache.activity(gone).is_none());
    assert!(cache.session_title(gone, "s").is_none());
}
