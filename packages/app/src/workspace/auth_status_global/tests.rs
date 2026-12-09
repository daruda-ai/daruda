//! The Global's wiring only; probe ordering is tested with
//! `daruda_agent::accounts::auth_status::AuthStatusReadings`.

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
fn probes_recorded_through_the_global_reach_the_snapshot(cx: &mut TestAppContext) {
    let dropped = LoginTarget::Managed {
        id: AccountId::new(),
        recipe: AccountRecipeId::Claude,
    };
    cx.update(|cx| {
        for target in [system(), dropped] {
            let ticket = begin_probe(cx, target, false).expect("first probe installs the cache");
            record(cx, ticket, reading("claude.ai"));
        }
        let ticket = begin_probe(cx, system(), false).expect("probe");
        abandon_probe(cx, ticket);
        assert!(begin_probe(cx, system(), false).is_some());

        retain_known(cx, &AccountsState::default());

        assert_eq!(method(cx, system()).as_deref(), Some("claude.ai"));
        assert!(method(cx, dropped).is_none());
    });
}

/// Reading before anything installed the cache is "not read yet", not a
/// panic — the Settings window can render before any Workspace exists.
#[gpui::test]
fn an_absent_cache_is_empty_rather_than_missing(cx: &mut TestAppContext) {
    cx.update(|cx| assert!(snapshot(cx).is_empty()));
}
