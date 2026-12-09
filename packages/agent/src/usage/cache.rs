//! Per-account cache of what the Usage tab shows: plan-rate limits,
//! locally-aggregated activity, and the session titles kept after their
//! panes close.

use std::collections::HashMap;

use daruda_store::accounts::{AccountRecipeId, AccountSelection, AccountsState};
use daruda_store::project::types::SessionTitle;

use crate::activity::ActivityStats;
use crate::http::FetchError;
use crate::usage::{ProviderUsage, UsageOutcome};

/// Which account's usage a cache entry belongs to. The auth domain is part of
/// the key because [`AccountSelection::SystemDefault`] names a *different*
/// login in each domain — the ambient Claude login and the ambient Codex login
/// would otherwise collide on one slot and overwrite each other every tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UsageKey {
    pub recipe: AccountRecipeId,
    pub account: AccountSelection,
}

/// Per-account cache of the two usage quantities the Usage tab renders —
/// plan-rate limits and locally-aggregated activity. Encapsulates the maps
/// behind typed getters/setters so callers never reach into a raw `HashMap`;
/// the setters return whether a *visible* field changed, letting the caller
/// decide whether to repaint.
#[derive(Debug, Default)]
pub struct PerAccountUsage {
    usage: HashMap<UsageKey, UsageOutcome>,
    /// Keyed the same way `usage` is — a plain `AccountSelection` key would
    /// let Claude's and Codex's `SystemDefault` ambient logins collide on
    /// one slot (see [`UsageKey`]'s own doc).
    activity: HashMap<UsageKey, ActivityStats>,
    session_titles: Vec<SessionTitle>,
}

impl PerAccountUsage {
    /// Every kept session title, in the order they were set; what a saved
    /// workspace persists.
    pub fn session_titles(&self) -> &[SessionTitle] {
        &self.session_titles
    }

    /// Replace the kept titles wholesale, as a restored workspace does.
    pub fn restore_session_titles(&mut self, titles: Vec<SessionTitle>) {
        self.session_titles = titles;
    }

    pub fn session_title(&self, key: UsageKey, session_id: &str) -> Option<&str> {
        self.session_titles
            .iter()
            .find(|entry| {
                entry.recipe == key.recipe
                    && entry.account == key.account.to_persisted()
                    && entry.session_id == session_id
            })
            .map(|entry| entry.title.as_str())
    }

    /// Set or clear (`None`, or blank after trimming) one session's title.
    /// Returns `true` when the kept title changed.
    pub fn set_session_title(
        &mut self,
        key: UsageKey,
        session_id: &str,
        title: Option<&str>,
    ) -> bool {
        let title = title.map(str::trim).filter(|title| !title.is_empty());
        if self.session_title(key, session_id) == title {
            return false;
        }
        self.session_titles.retain(|entry| {
            entry.recipe != key.recipe
                || entry.account != key.account.to_persisted()
                || entry.session_id != session_id
        });
        if let Some(title) = title {
            self.session_titles.push(SessionTitle {
                recipe: key.recipe,
                account: key.account.to_persisted(),
                session_id: session_id.to_owned(),
                title: title.to_owned(),
            });
        }
        true
    }

    /// What the last poll established for `key`. `Pending` before the first
    /// one lands, so callers never have to treat "absent" separately.
    pub fn usage(&self, key: UsageKey) -> UsageOutcome {
        self.usage.get(&key).cloned().unwrap_or_default()
    }

    /// The cached activity aggregate for `key`, if any has landed.
    pub fn activity(&self, key: UsageKey) -> Option<&ActivityStats> {
        self.activity.get(&key)
    }

    /// Fold a fetch result into `key`'s outcome; returns `true` when what is on
    /// screen changed, so only a meaningful change triggers a repaint.
    /// `UsageOutcome::rendered_key` is what "on screen" means, so a newly
    /// rendered field can't be left out of this comparison by accident.
    pub fn advance_usage(
        &mut self,
        key: UsageKey,
        result: Result<ProviderUsage, FetchError>,
    ) -> bool {
        let prev = self.usage(key);
        let next = prev.clone().advance(result);
        let visible_changed = prev.rendered_key() != next.rendered_key();
        self.usage.insert(key, next);
        visible_changed
    }

    /// Insert/replace the activity aggregate for `key`; returns `true` when
    /// it differs from the prior entry (a quiet tick that found no new JSONL
    /// lines returns `false`, so an idle pane doesn't repaint).
    pub fn set_activity(&mut self, key: UsageKey, activity: ActivityStats) -> bool {
        if self.activity.get(&key) == Some(&activity) {
            return false;
        }
        self.activity.insert(key, activity);
        true
    }

    /// Drop every cached quantity, across all domains, for a managed account
    /// `state` no longer lists — so no usage lingers under a dangling
    /// selection. The system-default entries are never touched.
    pub fn retain_known(&mut self, state: &AccountsState) {
        let known = |account: AccountSelection| match account {
            AccountSelection::Managed(id) => state.find(id).is_some(),
            AccountSelection::SystemDefault => true,
        };
        self.usage.retain(|key, _| known(key.account));
        self.activity.retain(|key, _| known(key.account));
        self.session_titles
            .retain(|entry| known(AccountSelection::from_persisted(entry.account)));
    }
}
