//! `impl Workspace` ops for the Agent chat pane, split by concern into the
//! child modules below (pane construction, notifications, mode/config, links,
//! accessors); this file keeps their pure helpers. They need `Workspace`
//! state (default permission mode, per-event `syntax_theme`, `report_error`);
//! per-event folding and render-listener ops live on [`AgentChatView`].
//!
//! The ACP connection + event pump live in the sibling
//! [`super::agent_chat_connect_ops`]; the prompt-queue send/edit/cancel
//! routing lives in [`super::agent_chat_queue_ops`]. Telegram relay lives in
//! [`super::remote_ops`]; `agent_chat_ops/notify.rs` only tees into it from
//! `maybe_notify_agent_event` and `fire_activity_completion`.
//!
//! [`AgentChatView`]: daruda_chat::view::AgentChatView

pub(crate) mod chat_open;
mod links;
mod mode_config;
mod notify;
mod pane_access;
mod pane_build;
#[cfg(feature = "screenshot")]
mod shots;

pub(in crate::workspace) use pane_build::LaneCwds;
#[cfg(feature = "screenshot")]
pub(crate) use shots::{QuestionShot, ThoughtsShot};

use daruda_config::AgentLaunch;
use daruda_store::project::{LaneSessionHost, PaneCwd};
use std::path::PathBuf;

use daruda_chat::view::AgentIdentity;

/// The catalog's default agent id — the first entry, or the built-in Claude id
/// if the catalog is somehow empty (the config layer guarantees non-empty, so
/// the fallback is purely defensive).
pub(super) fn catalog_default_id(agents: &[daruda_config::AgentDefinition]) -> String {
    agents
        .first()
        .map(|a| a.id.clone())
        .unwrap_or_else(|| daruda_config::AgentDefinition::claude_default().id)
}

pub(super) fn agent_name_for(agents: &[daruda_config::AgentDefinition], agent_id: &str) -> String {
    agents
        .iter()
        .find(|a| a.id == agent_id)
        .map(|a| a.name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| agent_id.to_string())
}

/// Pure core of [`Workspace::resolve_restored_agent`] — decide the effective
/// agent for a restored pane and whether its persisted session id survives.
/// Factored out of the workspace so it is unit-testable without gpui.
///
/// [`Workspace::resolve_restored_agent`]: crate::workspace::Workspace::resolve_restored_agent
fn resolve_restored_agent(
    agents: &[daruda_config::AgentDefinition],
    persisted_agent_id: Option<String>,
) -> (String, bool) {
    let owner =
        persisted_agent_id.unwrap_or_else(|| daruda_config::AgentDefinition::claude_default().id);
    if agents.iter().any(|a| a.id == owner) {
        (owner, true)
    } else {
        (catalog_default_id(agents), false)
    }
}

/// Pure core of the agent-id choice for a freshly opened pane: keep `last`
/// when still in the catalog, else fall back to `agents[0]`. Factored out for
/// unit-testability without gpui.
fn resolve_open_agent_id(agents: &[daruda_config::AgentDefinition], last: Option<&str>) -> String {
    last.filter(|id| agents.iter().any(|a| a.id == *id))
        .map(str::to_owned)
        .unwrap_or_else(|| catalog_default_id(agents))
}

/// Cwd outcome fed into [`Workspace::build_agent_chat_pane`]'s status
/// derivation. One enum (not a `cwd` + separate error-reason pair that could
/// disagree) so an unattachable pane carries its own reason as its own variant.
///
/// [`Workspace::build_agent_chat_pane`]: crate::workspace::Workspace::build_agent_chat_pane
enum PaneCwdOutcome {
    /// Normal resolution: `Some` parks the pane `Idle` with that cwd; `None`
    /// parks it in the generic "no working directory" error (cwd-less restore).
    Ready(Option<PaneCwd>),
    /// Cwd unresolvable — parks the pane in `Error` with the given
    /// (already-localized) reason, cwd `None`.
    Blocked(String),
}

/// Why a fresh pane has nowhere to attach. Two variants because they are
/// fixed in different places, and the blocked pane has to say which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PaneCwdBlocked {
    /// A legacy `Raw` + `{{cwd}}` launch with no remote path to substitute.
    NoRemotePath,
    /// The lane's session host holds a value the launch quoting cannot carry.
    UnusableSessionHost(crate::lane::session_host::SessionHostError),
}

/// Pure core of [`Workspace::resolve_new_pane_cwd`]: decide `Local` vs.
/// `Remote` cwd for a fresh pane, mirroring what its first connect will
/// resolve (`resolve_session_command` in `crate::agent::launch_resolve`) so a
/// freshly opened pane's `PaneCwd` — the value the rest of the app reads via
/// `PaneCwd::as_local`/`into_local` — already agrees with where the session
/// actually attaches.
///
/// Two shapes have nowhere to attach and block the pane rather than guess:
/// the legacy `Raw` + `{{cwd}}` escape hatch with no non-blank `remote_cwd`
/// to substitute, and a lane whose resolved host the launch quoting cannot
/// carry (see `session_host::effective_session_host`). Every other launch
/// resolves through `session_host` to a remote path or the lane's own local
/// one.
///
/// [`Workspace::resolve_new_pane_cwd`]: crate::workspace::Workspace::resolve_new_pane_cwd
fn resolve_new_pane_cwd_core(
    launch: &AgentLaunch,
    local_cwd: Option<PathBuf>,
    remote_cwd: Option<String>,
    session_host: Option<&LaneSessionHost>,
    session_host_catalog: &[daruda_config::SessionHostEntry],
    session_host_tombstones: &[daruda_config::SessionHostTombstone],
) -> Result<Option<PaneCwd>, PaneCwdBlocked> {
    if matches!(launch, AgentLaunch::Raw(command) if command.contains(daruda_config::agent::CWD_TOKEN))
    {
        // A blank remote_cwd has nothing to substitute for the remote path
        // — treat it the same as `None` rather than letting it flow into
        // `AgentLaunch::wrap` and produce a broken `cd  && ...` command.
        return remote_cwd
            .filter(|cwd| !cwd.trim().is_empty())
            .map(PaneCwd::Remote)
            .map(Some)
            .ok_or(PaneCwdBlocked::NoRemotePath);
    }
    let Some(local_cwd) = local_cwd else {
        return Ok(None); // no active lane at all
    };
    let host = crate::lane::session_host::effective_session_host(
        session_host,
        remote_cwd.as_deref(),
        launch,
        session_host_catalog,
        session_host_tombstones,
    )
    .map_err(|unusable| PaneCwdBlocked::UnusableSessionHost(unusable.reason))?;
    Ok(Some(match host.session_path() {
        Some(remote_path) => PaneCwd::Remote(remote_path.to_string()),
        None => PaneCwd::Local(local_cwd),
    }))
}

/// Whether to raise the notification: the channel must be enabled, and it is
/// suppressed only when the app is foreground AND the firing pane is on
/// screen (the user is already looking at it). Mirrors the hook-notification
/// gate.
pub(in crate::workspace) fn should_notify_agent_event(
    enabled: bool,
    skip_pane_in_view: bool,
    app_active: bool,
    pane_on_screen: bool,
) -> bool {
    enabled && !(skip_pane_in_view && app_active && pane_on_screen)
}

/// A catalog agent as a chat pane is given it: the mark is looked up here,
/// where the agent catalog's icons live.
pub(super) fn agent_identity(id: String, name: String) -> AgentIdentity {
    AgentIdentity {
        icon: daruda_config::agent::icon::icon_for_agent(&id),
        id,
        name,
    }
}

#[cfg(test)]
mod tests;
