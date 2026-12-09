//! What one attempt hands back to the scheduler.

use super::{NodeFailure, Waiting};
use daruda_acp::UsageView;
use std::path::PathBuf;

/// One tool call a node's turn made, as the protocol reported it.
///
/// The name is the protocol's coarse `kind` (`read`, `execute`, …) and not the
/// agent's own tool name: that is resolved through the session's adapter, which
/// a runner does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolUse {
    pub name: String,
    pub outcome: ToolOutcome,
}

/// How a tool call ended. `Unsettled` is its own answer, not a failure: a turn
/// that ended while a call was still running says something a reader needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOutcome {
    Ok,
    Failed,
    Unsettled,
}

/// What one attempt produced. Carries more than a verdict because the
/// scheduler has to archive evidence and carry usage forward.
#[derive(Debug, Clone, PartialEq)]
pub struct RunResult {
    pub outcome: Result<(), NodeFailure>,
    /// Files this attempt wrote under `log_dir` — the scheduler archives
    /// these alongside the node's output and feeds their paths to a repair.
    pub artifacts: Vec<PathBuf>,
    /// Usage at session end. `None` for a command node, and for an agent
    /// whose adapter reports none.
    pub usage: Option<UsageView>,
    /// What this call spent waiting for a person, and what they said.
    ///
    /// The run's own deadline is an absolute `Instant`, so the node clock
    /// stopping does nothing for it — `total` is what the scheduler
    /// subtracts so a long approval does not end the run the moment it is
    /// granted. It rides on the result because every scheduler call passes
    /// through `Run::accounted_call`, which keeps one accounting path.
    pub waiting: Waiting,
    /// Whether this call used a second turn to correct its output.
    ///
    /// Recorded because it consumes another budget unit: without it, a node
    /// that only passed on its correction is byte-identical in the record to
    /// How many prompts this call sent, the first included.
    ///
    /// Recorded because every turn past the first spends a budget unit:
    /// without it, a node that only got there on its third turn is
    /// byte-identical in the record to one that got it right first time.
    pub turns: u32,
    /// What tools the turn used, in the order it reached for them. A
    /// diagnostic aid, not a decision input — nothing in the engine reads it.
    pub tools: Vec<ToolUse>,
    /// Whether this call's own report is what stopped the run — an overage
    /// stop. A turn that still ended cleanly is then judged and kept.
    pub stopped_the_run: bool,
}
