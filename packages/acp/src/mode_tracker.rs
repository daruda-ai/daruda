//! Session-mode ownership for a live ACP connection.
//!
//! The protocol reports the agent's session mode on two channels: a
//! `CurrentModeUpdate` notification carrying only the new mode **id**, and the
//! `Mode`-category entry of the full config-option set (`ConfigOptionUpdate`
//! notifications and `set_config_option` replies), which carries the whole
//! advertised list. Neither is complete on its own — the id-only channel can't
//! report a list the agent rebuilt per model, and the option channel is not the
//! one the agent uses to announce a plain mode switch.
//!
//! [`ModeTracker`] folds both into the single [`ModeStateView`] it owns, so the
//! host receives one reconciled mode fact ([`crate::session::AcpEvent::ModeChanged`])
//! and never has to reconcile two mirrors itself. The `Mode` config option is
//! stripped on the way out for the same reason: mode reaches the host as mode,
//! not as a config option the host would have to recognize.

use std::sync::{Arc, Mutex};

use crate::model::{ConfigOptionCategoryView, ConfigOptionView, ModeStateView};

/// The result of folding a fresh config-option set into the tracker.
pub(crate) struct ConfigOptionsFold {
    /// `Some` only when the mode state actually changed — the caller emits a
    /// `ModeChanged` for it and stays silent otherwise, so an option change
    /// that leaves mode alone (a model or effort pick) causes no mode traffic.
    pub(crate) mode: Option<ModeStateView>,
    /// The option set with the `Mode` entry removed.
    pub(crate) options: Vec<ConfigOptionView>,
}

/// Owns the current [`ModeStateView`] for one connection.
///
/// Cheap to clone (shared handle) because the notification handler and the
/// connection task are separate closures built before the session exists — the
/// same reason [`crate::session`]'s permission parks are shared this way.
///
/// A tracker is **inert** until [`ModeTracker::seed`] gives it a mode state, and
/// permanently inert when seeded with `None`. That keeps "does this agent have
/// modes at all" a connect-time decision: an agent that advertised no
/// `SessionModeState` never grows mode affordances mid-session, and a
/// notification replayed during `session/load` (which arrives before the load
/// response seeds the authoritative state) can't race ahead of it.
#[derive(Clone, Default)]
pub(crate) struct ModeTracker {
    state: Arc<Mutex<Option<ModeStateView>>>,
}

impl ModeTracker {
    /// Install the connect-time mode state — the `session/new` / `session/load`
    /// response's `SessionModeState`, after any configured initial mode has been
    /// applied to it. `None` marks the agent as having no modes.
    pub(crate) fn seed(&self, modes: Option<ModeStateView>) {
        *self.lock() = modes;
    }

    /// Fold a `CurrentModeUpdate`'s mode id in. Returns the new state only when
    /// it changed.
    ///
    /// The id is taken at face value even when it is absent from the advertised
    /// list: the agent is authoritative about the mode it is in, and refusing an
    /// unrecognized id is what let a rebuilt-list session drift out of sync. The
    /// matching list follows on the option channel.
    pub(crate) fn apply_current_mode(&self, mode_id: String) -> Option<ModeStateView> {
        let mut guard = self.lock();
        let state = guard.as_mut()?;
        if state.current == mode_id {
            return None;
        }
        state.current = mode_id;
        Some(state.clone())
    }

    /// Fold a full config-option set in: update the mode state from its `Mode`
    /// entry and strip that entry from the set handed to the host.
    pub(crate) fn fold_config_options(&self, options: Vec<ConfigOptionView>) -> ConfigOptionsFold {
        let mut guard = self.lock();
        let mode = match (guard.as_mut(), ModeStateView::from_config_options(&options)) {
            (Some(state), Some(fresh)) if *state != fresh => {
                *state = fresh.clone();
                Some(fresh)
            }
            _ => None,
        };
        drop(guard);
        ConfigOptionsFold {
            mode,
            options: strip_mode_options(options),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<ModeStateView>> {
        self.state.lock().expect("mode tracker mutex poisoned")
    }
}

/// Drop every `Mode`-category option. Applied to every option set that reaches
/// the host, including the connect-time one, so the host has exactly one
/// representation of mode.
pub(crate) fn strip_mode_options(options: Vec<ConfigOptionView>) -> Vec<ConfigOptionView> {
    options
        .into_iter()
        .filter(|o| o.category != ConfigOptionCategoryView::Mode)
        .collect()
}

#[cfg(test)]
mod tests;
