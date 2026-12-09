use super::*;
use daruda_store::accounts::{AccountId, AccountRecipeId};
use gpui::TestAppContext;

fn system() -> LoginTarget {
    LoginTarget::System {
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

fn method(cx: &App, target: LoginTarget) -> Option<String> {
    snapshot(cx)
        .get(&target)
        .and_then(|s| s.auth_method.clone())
}

#[gpui::test]
fn a_reading_is_kept_per_scope(cx: &mut TestAppContext) {
    let managed = LoginTarget::Managed {
        id: AccountId::new(),
        recipe: AccountRecipeId::Claude,
    };
    cx.update(|cx| {
        install_if_absent(cx);
        let a = begin_probe(cx, system(), false).expect("first probe");
        let b = begin_probe(cx, managed, false).expect("other scope is unrelated");
        record(cx, a, reading("claude.ai"));
        record(cx, b, reading("console"));
        // The two scopes must not alias — one is the user's own home, the
        // other an account, and confusing them is how a metered login gets
        // reported as the free one.
        assert_eq!(method(cx, system()).as_deref(), Some("claude.ai"));
        assert_eq!(method(cx, managed).as_deref(), Some("console"));
    });
}

/// An equivalent request while one is in flight adds nothing but a
/// subprocess — reopening Settings must not pile them up.
#[gpui::test]
fn a_duplicate_probe_is_refused_while_one_is_in_flight(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_if_absent(cx);
        let first = begin_probe(cx, system(), false).expect("first probe");
        assert!(begin_probe(cx, system(), false).is_none());
        record(cx, first, reading("claude.ai"));
        assert!(
            begin_probe(cx, system(), false).is_some(),
            "once it has answered the scope is free again"
        );
    });
}

/// A login just changed the credentials, so its reading has to start even
/// with an older probe still running.
#[gpui::test]
fn a_login_supersedes_a_probe_in_flight(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_if_absent(cx);
        let stale = begin_probe(cx, system(), false).expect("first probe");
        let fresh = begin_probe(cx, system(), true).expect("a login outranks it");
        record(cx, fresh, reading("console"));
        // The older probe answers last, describing credentials that have
        // since been replaced — it must not win the slot.
        record(cx, stale, reading("claude.ai"));
        assert_eq!(method(cx, system()).as_deref(), Some("console"));
    });
}

#[gpui::test]
fn a_later_reading_replaces_the_earlier_one(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_if_absent(cx);
        let first = begin_probe(cx, system(), false).expect("probe");
        record(cx, first, reading("claude.ai"));
        let second = begin_probe(cx, system(), false).expect("probe");
        record(cx, second, reading("console"));
        assert_eq!(method(cx, system()).as_deref(), Some("console"));
    });
}

/// A probe that produced nothing must free its scope, or the next one is
/// mistaken for a duplicate forever.
#[gpui::test]
fn an_abandoned_probe_frees_its_scope(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_if_absent(cx);
        let ticket = begin_probe(cx, system(), false).expect("probe");
        abandon_probe(cx, ticket);
        assert!(begin_probe(cx, system(), false).is_some());
        assert!(method(cx, system()).is_none(), "and records nothing");
    });
}

/// A deleted account's method must not outlive it — the next account to
/// take that scope would inherit a claim about credentials it never had.
/// Only the account the list dropped goes: the kept one and the ambient
/// home are not about it.
#[gpui::test]
fn an_account_the_list_drops_reads_as_unknown(cx: &mut TestAppContext) {
    let managed = |id| LoginTarget::Managed {
        id,
        recipe: AccountRecipeId::Claude,
    };
    let (dropped, kept) = (AccountId::new(), AccountId::new());
    let list = AccountsState {
        accounts: vec![daruda_store::accounts::ManagedAccount {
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
    cx.update(|cx| {
        install_if_absent(cx);
        for target in [system(), managed(dropped), managed(kept)] {
            let ticket = begin_probe(cx, target, false).expect("probe");
            record(cx, ticket, reading("claude.ai"));
        }
        // In flight when the list changes: its ticket goes too.
        begin_probe(cx, managed(dropped), false).expect("probe");

        retain_known(cx, &list);

        assert!(method(cx, managed(dropped)).is_none());
        assert!(
            begin_probe(cx, managed(dropped), false).is_some(),
            "and the scope is probeable again"
        );
        assert!(method(cx, managed(kept)).is_some());
        assert!(method(cx, system()).is_some());
    });
}

/// Reading before anything installed the cache is "not read yet", not a
/// panic — the Settings window can render before any Workspace exists.
#[gpui::test]
fn an_absent_cache_is_empty_rather_than_missing(cx: &mut TestAppContext) {
    cx.update(|cx| assert!(snapshot(cx).is_empty()));
}
