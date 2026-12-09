//! The agent catalog row's Environment field: the `KEY=value` text a user
//! types, and the three-state [`daruda_config::AgentDefinition::env`] it
//! stands for.
//!
//! The text form itself is [`daruda_config::env_lines`]'s — an MCP server's
//! env is edited as the same one-`KEY=value`-per-line block, so both fields
//! share one parser rather than one each. Only the mapping below is specific to the
//! catalog, and it is the whole reason this file exists: a field the user
//! emptied has to say *which* empty it means.

use daruda_config::env_lines::{format_env_lines, parse_env_lines};
use std::collections::BTreeMap;

/// `env` as the field's text — one `KEY=value` per line. Empty for a
/// definition that states no environment *and* for one stating an empty one:
/// the field cannot show the difference, which is why [`stated_env`] resolves
/// it from the preset instead of from the text alone.
pub(crate) fn env_field_text(env: Option<&[(String, String)]>) -> String {
    format_env_lines(&env.unwrap_or_default().iter().cloned().collect())
}

/// The environment a row states, given the text it holds and `base` — the
/// environment its preset ships (`None` for a custom row, or a preset that
/// ships none).
///
/// Empty text *clears* rather than un-states whenever there is something to
/// clear: the row loaded the preset's environment into the field, so an
/// emptied field is the user opting out, and only `Some(vec![])` says that
/// (see [`daruda_config::AgentDefinition::env`]). With nothing to opt out of,
/// it writes no key at all, leaving the row free to pick up a preset default
/// added later.
///
/// `Err` names what the user has to fix first, which the caller turns into the
/// section's inline diagnostic.
pub(crate) fn stated_env(
    text: &str,
    base: Option<&[(String, String)]>,
) -> Result<Option<Vec<(String, String)>>, EnvFieldError> {
    let lines = parse_env_lines(text).map_err(|err| EnvFieldError::MalformedLine(err.line))?;
    if let Some((name, _)) = lines
        .iter()
        .find(|(name, _)| !daruda_config::is_valid_env_name(name))
    {
        return Err(EnvFieldError::UnusableName(name.clone()));
    }
    // Through the same funnel the `[[agents]]` load path uses, so a value
    // typed here and one read from disk are ordered identically — which is
    // what lets the preset diff decide on content. A no-op after the check
    // above; calling it is what keeps the invariant one named rule rather
    // than an incidental property of `parse_env_lines`' `BTreeMap`.
    let parsed = daruda_config::canonical_env(lines);
    if parsed.is_empty() && base.is_none_or(<[(String, String)]>::is_empty) {
        return Ok(None);
    }
    Ok(Some(parsed))
}

/// Why a row's Environment text cannot become a value.
///
/// Two variants because they are two different mistakes with two different
/// fixes, and the inline diagnostic has to say which one: a line that is not
/// `KEY=value` at all, versus a well-formed line whose name daruda cannot put
/// into a launch command.
///
/// The name check lives here rather than in the shared
/// [`parse_env_lines`] because that parser also backs the MCP server editor,
/// whose env lands in a JSON `env` map and never reaches a shell — the
/// charset restriction is this field's, not the text form's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnvFieldError {
    /// The line carries no `=`, or nothing before it.
    MalformedLine(String),
    /// The name is outside `[A-Za-z_][A-Za-z0-9_]*` — see
    /// [`daruda_config::is_valid_env_name`] for why nothing downstream can
    /// carry it, and `daruda_config::assemble_launch_command`'s preconditions
    /// for what a remote launch would otherwise do with it.
    UnusableName(String),
}

/// Whether `text` states the same environment as `base` — compared on parsed
/// pairs rather than raw text so `K = v` does not read as an override of
/// `K=v`. Text that does not parse is not the preset's value either, so it
/// reads as an override; saving is what reports why.
pub(crate) fn env_follows_base(text: &str, base: &[(String, String)]) -> bool {
    let parsed: Option<BTreeMap<String, String>> = parse_env_lines(text).ok();
    parsed.is_some_and(|parsed| parsed.into_iter().collect::<Vec<_>>() == base)
}

#[cfg(test)]
mod tests;
