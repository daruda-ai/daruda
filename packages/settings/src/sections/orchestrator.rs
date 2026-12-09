//! The orchestrator's Settings controls: enable, which agent, which account.
//!
//! The two pickers persist an `Option`, and an empty select value is what
//! carries the `None`. Both directions live here as pure functions so the
//! encoding is stated once rather than re-derived by the widget and the
//! reload path separately.

use daruda_config::Config;
use daruda_store::accounts::{AccountId, ManagedAccount};
use gpui::SharedString;

use crate::strings as s;
use daruda_ui::select;

/// The select value standing for "no explicit choice". Empty rather than a
/// sentinel word, because a select's value is also its option key and any
/// word would collide with a real agent id.
const UNSET: &str = "";

/// Agent options: the catalog, headed by the follow-the-catalog choice.
pub(crate) fn agent_options(config: &Config) -> Vec<select::SelectOption> {
    let mut opts = vec![select::SelectOption::new(
        UNSET,
        s::settings::orchestrator_agent_default(),
    )];
    opts.extend(
        config
            .resolved_agents()
            .into_iter()
            .map(|a| select::SelectOption::new(a.id, a.name)),
    );
    opts
}

/// Account options: the managed accounts, headed by the system default.
pub(crate) fn account_options(accounts: &[ManagedAccount]) -> Vec<select::SelectOption> {
    let mut opts = vec![select::SelectOption::new(
        UNSET,
        s::settings::orchestrator_account_system(),
    )];
    opts.extend(
        accounts
            .iter()
            .map(|a| select::SelectOption::new(a.id.0.to_string(), account_label(a))),
    );
    opts
}

/// How one managed account reads in the picker. Prefixed by its auth domain
/// because two domains can hold the same address.
fn account_label(account: &ManagedAccount) -> String {
    let identity = account
        .email
        .clone()
        .unwrap_or_else(s::settings::accounts_unknown_email);
    s::settings::orchestrator_account_option(
        s::settings::account_recipe_label(account.recipe),
        &identity,
    )
}

/// The select value the live config implies.
pub(crate) fn agent_select_value(config: &Config) -> SharedString {
    config
        .orchestrator
        .agent_id
        .clone()
        .map_or_else(|| SharedString::new_static(UNSET), SharedString::from)
}

/// Same, for the account picker.
pub(crate) fn account_select_value(config: &Config) -> SharedString {
    config.orchestrator.account_id.map_or_else(
        || SharedString::new_static(UNSET),
        |id| SharedString::from(id.0.to_string()),
    )
}

/// Inverse of [`agent_select_value`]: an empty pick is "follow the catalog".
pub(crate) fn agent_id_from_select(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

/// Inverse of [`account_select_value`]. An unparseable value cannot be one of
/// the options this module built, so it reads as the system default rather
/// than pinning the session to an account that does not exist.
pub(crate) fn account_id_from_select(value: &str) -> Option<AccountId> {
    uuid::Uuid::parse_str(value).ok().map(AccountId)
}

#[cfg(test)]
mod tests;
