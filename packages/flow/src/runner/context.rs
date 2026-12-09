//! What a runner is handed for one attempt.

use super::{CancelToken, OutputContract, Permission};
use crate::NodeId;
use std::path::Path;
use std::time::Duration;

/// Where one attempt runs and where it may write.
pub struct RunContext<'a> {
    pub node_id: &'a NodeId,
    /// 1-based policy attempt for this node. Not globally unique: nested
    /// repair generations can reset a child policy owner's counter.
    pub attempt: u32,
    /// When this attempt began, for the record's sake. Wall clock rather
    /// than `Instant` because what it becomes is a timestamp somebody lines
    /// up against other logs; a clock that jumps backwards costs the
    /// duration on one line and nothing else.
    pub started_at: std::time::SystemTime,
    /// Where this node runs — its own directory when it names one, and the
    /// run's otherwise.
    pub cwd: &'a Path,
    /// `<cwd>/.daruda/flow-runs/<run-id>/` — outputs land here.
    pub run_dir: &'a Path,
    /// `<run_dir>/logs/` — command output, transcripts, archived outputs.
    pub log_dir: &'a Path,
    /// The absolute path an agent node must write, or `None` for a command
    /// node. The runner does not derive this — the scheduler resolves it
    /// from the node's `output` against `run_dir`.
    pub output: Option<&'a Path>,
    /// Monotonic evidence id for this runner call. Attempts can restart
    /// inside a parent repair generation; evidence ids never do, so logs
    /// and archived outputs do not collide.
    pub evidence_seq: u32,
    /// What this attempt's output has to be for the node to pass, when the
    /// node owes one. `None` exactly when `output` is: a command node and a
    /// repair's fix session owe no file, and a contract on either would
    /// fail them for not writing something never asked for.
    pub contract: Option<&'a dyn OutputContract>,
    /// How many prompts this attempt may send, the first included.
    ///
    /// Rides here rather than being read off the node, for the same reason
    /// `contract` does: the runner is handed what it may do, not the flow to
    /// work it out from. A fix session and a command node get 1 — there is
    /// nothing for a second turn to change.
    pub max_turns: u32,
    pub timeout: Duration,
    pub permission: Permission<'a>,
    /// The run's stop switch, observable mid-turn: a real runner watches it
    /// alongside the event stream and cancels the session it is holding.
    /// The scheduler only sees it between calls, which is too late to stop
    /// a turn that is already running.
    pub cancel: &'a CancelToken,
    /// Permission to spend one more budget unit on a correction turn inside
    /// this call — **a reservation, not a question**: `true` means the run's
    /// budget has already been charged for it.
    ///
    /// The scheduler charges the call's first turn before entering runner
    /// code. An additional turn has to use this door while the session is
    /// still open so the same ceiling covers both.
    pub reserve_extra_turn: &'a dyn Fn() -> bool,
    /// Told the process group a command started, so a resume after this
    /// process dies can end what it left running. Agent sessions never call it.
    pub spawned: &'a dyn Fn(SpawnedGroup),
    pub session: Option<crate::session::SessionPort<'a>>,
}

/// A command's process group, named so that a later process can tell it
/// from whatever else comes to hold the pid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnedGroup {
    pub leader: u32,
    pub identity: daruda_core::process::ProcessIdentity,
}
