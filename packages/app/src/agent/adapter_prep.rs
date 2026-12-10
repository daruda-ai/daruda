//! The one door through which the app's own chats and agent CLI runs (login,
//! auth status) prepare an ACP adapter. A flow run prepares inside its
//! runner, under the run's own cancel token.
//!
//! GPUI-free and blocking. It owns what every caller would otherwise repeat:
//! the shared install root, the offline guard for tests, where preparation
//! notices go, and ending every preparation before the process exits.

mod quiesce;

use std::time::Instant;

use daruda_acp::preparation::{PreparationCancellation, PreparationContext};
use daruda_acp::{AcpClientError, LaunchSpec, NodeProgress, PreparedAdapter};
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;

use quiesce::Quiesce;

/// Why preparation fails under test, where no adapter is ever installed.
pub(crate) const OFFLINE_PREPARATION: &str = "adapters are not prepared in tests";

/// Install (or reuse) and validate `spec`'s adapter.
///
/// **Blocking**: it may download Node.js or install the adapter. Run it on
/// the background executor, never the UI update thread.
pub(crate) fn prepare(
    spec: &LaunchSpec,
    cancellation: &PreparationCancellation,
    progress: &mut dyn FnMut(NodeProgress),
) -> Result<PreparedAdapter, AcpClientError> {
    // Tests must never prepare: it runs `npm` against the registry into the
    // shared install root.
    if cfg!(test) {
        return Err(daruda_acp::NodeError::Download(OFFLINE_PREPARATION.to_owned()).into());
    }
    // Held to the end of the call, so quit also waits for the working
    // directories to be removed, not only for the package manager to die.
    let _running = QUIESCE.enter();
    let canceled = || cancellation.is_canceled() || QUIESCE.quitting();
    let context = PreparationContext::new(&canceled, &log_notice);
    let adapter = daruda_acp::launch_env::prepare_adapter(
        spec,
        &daruda_store::persistence::node_install_dir(),
        progress,
        &context,
    )?;
    context.check()?;
    Ok(adapter)
}

/// Cancel every preparation, running or yet to start. Called once the app
/// is quitting: a package manager runs in its own process group, so it would
/// otherwise outlive the process and finish an install nothing publishes.
pub(crate) fn quit_begin() {
    QUIESCE.begin_quit();
}

/// Block until no preparation is running, or `until`. `false` means one was
/// still running at the deadline.
pub(crate) fn quit_wait(until: Instant) -> bool {
    QUIESCE.wait_idle(until)
}

/// Whether the app is quitting, which fails every preparation.
pub(crate) fn quitting() -> bool {
    QUIESCE.quitting()
}

static QUIESCE: Quiesce = Quiesce::new();

/// Record a preparation notice (a cached-version fallback, a deferred
/// cleanup) in the log.
fn log_notice(detail: &str) {
    LogWriter::log(
        ErrorReport::new("ACP adapter preparation notice")
            .severity(ErrorSeverity::Warning)
            .with_context("detail", detail)
            .at(file!(), line!())
            .build(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_never_prepare_an_adapter() {
        let spec = LaunchSpec {
            command: "npx -y @agentclientprotocol/claude-agent-acp@latest".into(),
            strip_env: Vec::new(),
        };
        let Err(error) = prepare(&spec, &PreparationCancellation::default(), &mut |_| {}) else {
            panic!("a test run prepared an adapter");
        };
        assert!(error.to_string().contains(OFFLINE_PREPARATION), "{error}");
    }
}
