//! Tests for the public `daruda_agent::accounts::auth_status::AuthStatusReadings` API.

use daruda_agent::accounts::LoginTarget;
use daruda_agent::accounts::auth_status::{AuthStatus, AuthStatusReadings};
use daruda_store::accounts::{AccountId, AccountRecipeId, AccountsState, ManagedAccount};

fn system() -> LoginTarget {
    LoginTarget::System {
        recipe: AccountRecipeId::Claude,
    }
}

fn managed(id: AccountId) -> LoginTarget {
    LoginTarget::Managed {
        id,
        recipe: AccountRecipeId::Claude,
    }
}

fn reading(method: &str) -> AuthStatus {
    AuthStatus {
        logged_in: true,
        auth_method: Some(method.to_owned()),
        ..AuthStatus::default()
    }
}

fn method(readings: &AuthStatusReadings, target: LoginTarget) -> Option<String> {
    readings
        .readings()
        .get(&target)
        .and_then(|s| s.auth_method.clone())
}

#[test]
fn a_reading_is_kept_per_scope() {
    let mut readings = AuthStatusReadings::default();
    let other = managed(AccountId::new());
    let a = readings.begin_probe(system(), false).expect("first probe");
    let b = readings
        .begin_probe(other, false)
        .expect("other scope is unrelated");
    readings.record(a, reading("claude.ai"));
    readings.record(b, reading("console"));
    // The two scopes must not alias — one is the user's own home, the other
    // an account, and confusing them is how a metered login gets reported as
    // the free one.
    assert_eq!(method(&readings, system()).as_deref(), Some("claude.ai"));
    assert_eq!(method(&readings, other).as_deref(), Some("console"));
}

/// An equivalent request while one is in flight adds nothing but a
/// subprocess — reopening Settings must not pile them up.
#[test]
fn a_duplicate_probe_is_refused_while_one_is_in_flight() {
    let mut readings = AuthStatusReadings::default();
    let first = readings.begin_probe(system(), false).expect("first probe");
    assert!(readings.begin_probe(system(), false).is_none());
    readings.record(first, reading("claude.ai"));
    assert!(
        readings.begin_probe(system(), false).is_some(),
        "once it has answered the scope is free again"
    );
}

/// A login just changed the credentials, so its reading has to start even
/// with an older probe still running.
#[test]
fn a_login_supersedes_a_probe_in_flight() {
    let mut readings = AuthStatusReadings::default();
    let stale = readings.begin_probe(system(), false).expect("first probe");
    let fresh = readings
        .begin_probe(system(), true)
        .expect("a login outranks it");
    readings.record(fresh, reading("console"));
    // The older probe answers last, describing credentials that have since
    // been replaced — it must not win the slot.
    readings.record(stale, reading("claude.ai"));
    assert_eq!(method(&readings, system()).as_deref(), Some("console"));
}

#[test]
fn a_later_reading_replaces_the_earlier_one() {
    let mut readings = AuthStatusReadings::default();
    let first = readings.begin_probe(system(), false).expect("probe");
    readings.record(first, reading("claude.ai"));
    let second = readings.begin_probe(system(), false).expect("probe");
    readings.record(second, reading("console"));
    assert_eq!(method(&readings, system()).as_deref(), Some("console"));
}

/// A probe that produced nothing must free its scope, or the next one is
/// mistaken for a duplicate forever.
#[test]
fn an_abandoned_probe_frees_its_scope() {
    let mut readings = AuthStatusReadings::default();
    let ticket = readings.begin_probe(system(), false).expect("probe");
    readings.abandon(ticket);
    assert!(readings.begin_probe(system(), false).is_some());
    assert!(method(&readings, system()).is_none(), "and records nothing");
}

/// A deleted account's method must not outlive it — the next account to
/// take that scope would inherit a claim about credentials it never had.
/// Only the account the list dropped goes: the kept one and the ambient
/// home are not about it.
#[test]
fn an_account_the_list_drops_reads_as_unknown() {
    let (dropped, kept) = (AccountId::new(), AccountId::new());
    let list = AccountsState {
        accounts: vec![ManagedAccount {
            id: kept,
            recipe: AccountRecipeId::Claude,
            email: None,
            organization: None,
            config_dir: std::path::PathBuf::from("/tmp/kept"),
            created_at: 0,
            last_authenticated_at: 0,
        }],
        ..AccountsState::default()
    };
    let mut readings = AuthStatusReadings::default();
    for target in [system(), managed(dropped), managed(kept)] {
        let ticket = readings.begin_probe(target, false).expect("probe");
        readings.record(ticket, reading("claude.ai"));
    }
    // In flight when the list changes: its ticket goes too.
    readings
        .begin_probe(managed(dropped), false)
        .expect("probe");

    assert!(readings.has_unknown(&list));
    readings.retain_known(&list);
    assert!(!readings.has_unknown(&list), "nothing left to drop");

    assert!(method(&readings, managed(dropped)).is_none());
    assert!(
        readings.begin_probe(managed(dropped), false).is_some(),
        "and the scope is probeable again"
    );
    assert!(method(&readings, managed(kept)).is_some());
    assert!(method(&readings, system()).is_some());
}
