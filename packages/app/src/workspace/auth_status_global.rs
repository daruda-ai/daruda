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

use daruda_agent::accounts::auth_status::AuthStatus;
use daruda_store::accounts::AccountsState;

pub(crate) use daruda_agent::accounts::LoginTarget;

/// Process-wide auth-status cache, keyed by the credentials it describes.
pub(crate) struct AuthStatusGlobal {
    readings: HashMap<LoginTarget, AuthStatus>,
    /// Newest probe issued per scope, and the newest that has answered.
    ///
    /// Two probes for one scope can overlap — one from opening Settings, one
    /// from a login that just landed — and they take however long a subprocess
    /// takes. Without an order the slower one wins the slot whichever it was,
    /// so a reading from *before* a login can overwrite the reading of that
    /// login. The same shape as `LoginAttempt` guards the login state machine.
    issued: HashMap<LoginTarget, u64>,
    answered: HashMap<LoginTarget, u64>,
    next: u64,
}

impl Global for AuthStatusGlobal {}

/// Install the (empty) cache if absent. Idempotent; every writer calls it, so
/// the first probe installs it whichever window starts one.
pub(crate) fn install_if_absent(cx: &mut App) {
    if !cx.has_global::<AuthStatusGlobal>() {
        cx.set_global(AuthStatusGlobal {
            readings: HashMap::new(),
            issued: HashMap::new(),
            answered: HashMap::new(),
            next: 1,
        });
    }
}

/// One probe about to start. `None` when a probe for this scope is already in
/// flight and `supersede` is false — an equivalent request, so the caller has
/// nothing to add by spawning a second subprocess.
///
/// `supersede: true` is for a caller whose reading is *newer than* whatever is
/// running: a login that just changed the credentials. That one has to start
/// even mid-flight, and the ticket it gets outranks the one already out.
pub(in crate::workspace) fn begin_probe(
    cx: &mut App,
    target: LoginTarget,
    supersede: bool,
) -> Option<ProbeTicket> {
    install_if_absent(cx);
    cx.update_global::<AuthStatusGlobal, Option<ProbeTicket>>(|g, _| {
        let in_flight = g.issued.get(&target).copied().unwrap_or(0)
            > g.answered.get(&target).copied().unwrap_or(0);
        if in_flight && !supersede {
            return None;
        }
        let seq = g.next;
        g.next += 1;
        g.issued.insert(target, seq);
        Some(ProbeTicket { target, seq })
    })
}

/// Permission to record one reading for one scope, in issue order.
#[derive(Debug, Clone, Copy)]
pub(in crate::workspace) struct ProbeTicket {
    target: LoginTarget,
    seq: u64,
}

/// Record a reading, firing `observe_global` on every window.
///
/// Dropped when a newer probe for the same scope has already answered: this
/// one describes credentials that have since been replaced.
pub(in crate::workspace) fn record(cx: &mut App, ticket: ProbeTicket, status: AuthStatus) {
    install_if_absent(cx);
    cx.update_global::<AuthStatusGlobal, _>(|g, _| {
        let answered = g.answered.get(&ticket.target).copied().unwrap_or(0);
        if ticket.seq < answered {
            return;
        }
        g.answered.insert(ticket.target, ticket.seq);
        g.readings.insert(ticket.target, status);
    });
}

/// Release a scope whose probe produced nothing, so a later one is not treated
/// as a duplicate of it forever.
pub(in crate::workspace) fn abandon_probe(cx: &mut App, ticket: ProbeTicket) {
    if cx.has_global::<AuthStatusGlobal>() {
        cx.update_global::<AuthStatusGlobal, _>(|g, _| {
            let answered = g.answered.get(&ticket.target).copied().unwrap_or(0);
            if ticket.seq > answered {
                g.answered.insert(ticket.target, ticket.seq);
            }
        });
    }
}

/// Drop what the cache holds about managed accounts `state` no longer lists,
/// so a stale method cannot outlive the account it belonged to — nor be
/// inherited by a later account minted under the same scope.
///
/// Writes only when there is something to drop: the caller runs on every
/// accounts change, and an update would wake every observer for nothing.
pub(in crate::workspace) fn retain_known(cx: &mut App, state: &AccountsState) {
    let known = |target: &LoginTarget| match target {
        LoginTarget::Managed { id, .. } => state.find(*id).is_some(),
        LoginTarget::System { .. } => true,
    };
    let Some(global) = cx.try_global::<AuthStatusGlobal>() else {
        return;
    };
    let stale = global.readings.keys().any(|t| !known(t))
        || global.issued.keys().any(|t| !known(t))
        || global.answered.keys().any(|t| !known(t));
    if stale {
        cx.update_global::<AuthStatusGlobal, _>(|g, _| {
            g.readings.retain(|t, _| known(t));
            g.issued.retain(|t, _| known(t));
            g.answered.retain(|t, _| known(t));
        });
    }
}

/// Clone of the current cache — what each window copies into its own mirror.
pub(crate) fn snapshot(cx: &App) -> HashMap<LoginTarget, AuthStatus> {
    cx.try_global::<AuthStatusGlobal>()
        .map(|g| g.readings.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
