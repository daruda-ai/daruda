//! Prepare a configured adapter without starting its ACP process.
//!
//! Known npm adapters retain a concrete Node runtime and an installation lease.
//! Custom launchers keep their execution path; environment stripping is shared.

use crate::PreparedAdapter;
use crate::connection::{AcpClientError, AdapterCommand, LaunchSpec};
use crate::node::{NodeProgress, command_needs_node, ensure_node_with_context};
use crate::preparation::PreparationContext;
use std::path::Path;

/// The adapter launch for `launch`: a runtime is provisioned only when the
/// command needs one, then [`LaunchSpec::strip_env`] is applied to whatever
/// shape that produced — the one strip site, so no branch can skip it.
///
/// The strip must run *after* runtime selection: the wrapper prefix it emits
/// hides the launcher token from [`command_needs_node`].
pub fn prepare_adapter_command(
    launch: &LaunchSpec,
    install_root: &Path,
    progress: &mut dyn FnMut(NodeProgress),
) -> Result<PreparedAdapter, AcpClientError> {
    prepare_adapter(
        launch,
        install_root,
        progress,
        &PreparationContext::default(),
    )
}

/// Prepare once, then retain this value across all sessions in a flow run.
pub fn prepare_adapter(
    launch: &LaunchSpec,
    install_root: &Path,
    progress: &mut dyn FnMut(NodeProgress),
    context: &PreparationContext<'_>,
) -> Result<PreparedAdapter, AcpClientError> {
    context.check()?;
    let npm_adapter = crate::npm_adapter::NpmAdapter::parse(&launch.command);
    let selected = if let Some(adapter) = npm_adapter {
        adapter.prepare(install_root, &launch.strip_env, progress, context)?
    } else if command_needs_node(&launch.command) {
        ensure_node_with_context(install_root, progress, context)?
            .wrap_command(&launch.command, install_root)
            .into()
    } else {
        AdapterCommand(launch.command.clone()).into()
    };
    context.check()?;
    Ok(selected.finalize(&launch.strip_env))
}

#[cfg(test)]
mod tests;
