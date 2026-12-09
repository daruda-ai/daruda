//! Cached "how did this sign-in happen" readings, app-wide.
//!
//! Kept in a Global for the same reason `accounts_global` is: any `Workspace`
//! may produce a reading, and every open Settings view shows it through its
//! own host.
//!
//! Read by *asking the CLI*, which costs a process spawn (through `npx` on a
//! default install), so this is a cache with named refresh points rather than
//! a poll: a login this app performed, and opening the Settings window. Those
//! are the only two moments the answer can have changed in a way the user is
//! about to look at.
//!
//! A scope with no entry means "not read yet", which the UI shows as nothing.
//! That is deliberately distinct from a reading that came back without a
//! method (an older CLI): the first is our ignorance, the second is theirs,
//! and neither may be rendered as a claim about how the user signed in.

use std::collections::HashMap;

use gpui::{App, BorrowAppContext, Global};

use daruda_agent::accounts::auth_status::{AuthStatus, AuthStatusReadings};
use daruda_store::accounts::AccountsState;

pub(crate) use daruda_agent::accounts::LoginTarget;
pub(in crate::workspace) use daruda_agent::accounts::auth_status::ProbeTicket;

/// Process-wide auth-status cache, keyed by the credentials it describes.
/// Probe ordering lives in [`AuthStatusReadings`]; this Global only makes it
/// app-wide and observable.
#[derive(Default)]
pub(crate) struct AuthStatusGlobal(AuthStatusReadings);

impl Global for AuthStatusGlobal {}

/// Install the (empty) cache if absent. Idempotent; every writer calls it, so
/// the first probe installs it whichever window starts one.
pub(crate) fn install_if_absent(cx: &mut App) {
    if !cx.has_global::<AuthStatusGlobal>() {
        cx.set_global(AuthStatusGlobal::default());
    }
}

/// One probe about to start; see [`AuthStatusReadings::begin_probe`].
pub(in crate::workspace) fn begin_probe(
    cx: &mut App,
    target: LoginTarget,
    supersede: bool,
) -> Option<ProbeTicket> {
    install_if_absent(cx);
    cx.update_global::<AuthStatusGlobal, Option<ProbeTicket>>(|g, _| {
        g.0.begin_probe(target, supersede)
    })
}

/// Record a reading, firing `observe_global` on every window.
pub(in crate::workspace) fn record(cx: &mut App, ticket: ProbeTicket, status: AuthStatus) {
    install_if_absent(cx);
    cx.update_global::<AuthStatusGlobal, _>(|g, _| g.0.record(ticket, status));
}

/// Release a scope whose probe produced nothing.
pub(in crate::workspace) fn abandon_probe(cx: &mut App, ticket: ProbeTicket) {
    if cx.has_global::<AuthStatusGlobal>() {
        cx.update_global::<AuthStatusGlobal, _>(|g, _| g.0.abandon(ticket));
    }
}

/// Drop what the cache holds about managed accounts `state` no longer lists.
///
/// Writes only when there is something to drop: the caller runs on every
/// accounts change, and an update would wake every observer for nothing.
pub(in crate::workspace) fn retain_known(cx: &mut App, state: &AccountsState) {
    let Some(global) = cx.try_global::<AuthStatusGlobal>() else {
        return;
    };
    if global.0.has_unknown(state) {
        cx.update_global::<AuthStatusGlobal, _>(|g, _| g.0.retain_known(state));
    }
}

/// Every scope's latest reading; empty before anything installed the cache.
pub(crate) fn snapshot(cx: &App) -> HashMap<LoginTarget, AuthStatus> {
    cx.try_global::<AuthStatusGlobal>()
        .map(|g| g.0.readings().clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
