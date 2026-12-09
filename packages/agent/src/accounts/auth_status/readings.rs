//! The latest `auth status` reading per credential scope, with probes ordered
//! so a slower, older probe cannot overwrite a newer answer.

use std::collections::HashMap;

use daruda_store::accounts::AccountsState;

use super::AuthStatus;
use crate::accounts::LoginTarget;

/// Auth-status readings keyed by the credentials they describe.
///
/// A scope with no reading means "not read yet", which is distinct from a
/// reading that came back without a method (an older CLI).
#[derive(Debug)]
pub struct AuthStatusReadings {
    readings: HashMap<LoginTarget, AuthStatus>,
    /// Newest probe issued per scope, and the newest that has answered.
    ///
    /// Two probes for one scope can overlap — one from opening Settings, one
    /// from a login that just landed — and they take however long a subprocess
    /// takes. Without an order the slower one wins the slot whichever it was,
    /// so a reading from *before* a login can overwrite the reading of that
    /// login.
    issued: HashMap<LoginTarget, u64>,
    answered: HashMap<LoginTarget, u64>,
    next: u64,
}

impl Default for AuthStatusReadings {
    fn default() -> Self {
        Self {
            readings: HashMap::new(),
            issued: HashMap::new(),
            answered: HashMap::new(),
            next: 1,
        }
    }
}

/// Permission to record one reading for one scope, in issue order.
#[derive(Debug, Clone, Copy)]
pub struct ProbeTicket {
    target: LoginTarget,
    seq: u64,
}

impl AuthStatusReadings {
    /// One probe about to start. `None` when a probe for this scope is already
    /// in flight and `supersede` is false — an equivalent request, so the
    /// caller has nothing to add by spawning a second subprocess.
    ///
    /// `supersede: true` is for a caller whose reading is *newer than*
    /// whatever is running: a login that just changed the credentials. That
    /// one has to start even mid-flight, and the ticket it gets outranks the
    /// one already out.
    pub fn begin_probe(&mut self, target: LoginTarget, supersede: bool) -> Option<ProbeTicket> {
        let in_flight = self.issued.get(&target).copied().unwrap_or(0)
            > self.answered.get(&target).copied().unwrap_or(0);
        if in_flight && !supersede {
            return None;
        }
        let seq = self.next;
        self.next += 1;
        self.issued.insert(target, seq);
        Some(ProbeTicket { target, seq })
    }

    /// Record a reading. Dropped when a newer probe for the same scope has
    /// already answered: this one describes credentials that have since been
    /// replaced.
    pub fn record(&mut self, ticket: ProbeTicket, status: AuthStatus) {
        let answered = self.answered.get(&ticket.target).copied().unwrap_or(0);
        if ticket.seq < answered {
            return;
        }
        self.answered.insert(ticket.target, ticket.seq);
        self.readings.insert(ticket.target, status);
    }

    /// Release a scope whose probe produced nothing, so a later one is not
    /// treated as a duplicate of it forever.
    pub fn abandon(&mut self, ticket: ProbeTicket) {
        let answered = self.answered.get(&ticket.target).copied().unwrap_or(0);
        if ticket.seq > answered {
            self.answered.insert(ticket.target, ticket.seq);
        }
    }

    /// Whether anything here is about a managed account `state` no longer
    /// lists — what [`Self::retain_known`] would drop. Lets a caller that
    /// must not write for nothing check first.
    pub fn has_unknown(&self, state: &AccountsState) -> bool {
        let known = |target: &LoginTarget| is_known(target, state);
        self.readings.keys().any(|t| !known(t))
            || self.issued.keys().any(|t| !known(t))
            || self.answered.keys().any(|t| !known(t))
    }

    /// Drop what is held about managed accounts `state` no longer lists, so a
    /// stale method cannot outlive the account it belonged to — nor be
    /// inherited by a later account minted under the same scope.
    pub fn retain_known(&mut self, state: &AccountsState) {
        self.readings.retain(|t, _| is_known(t, state));
        self.issued.retain(|t, _| is_known(t, state));
        self.answered.retain(|t, _| is_known(t, state));
    }

    /// Every scope's latest reading.
    pub fn readings(&self) -> &HashMap<LoginTarget, AuthStatus> {
        &self.readings
    }
}

fn is_known(target: &LoginTarget, state: &AccountsState) -> bool {
    match target {
        LoginTarget::Managed { id, .. } => state.find(*id).is_some(),
        LoginTarget::System { .. } => true,
    }
}
