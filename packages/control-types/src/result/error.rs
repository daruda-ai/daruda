//! Why a control command could not run.

use serde::{Deserialize, Serialize};

use super::{FlowInputProblem, FlowNotStartedReason, LaneHandle, NotResumableReason};
use crate::runs::RunHandle;

/// A command that cannot run. A branch the caller must take in the normal
/// course — a queued prompt, an already-idle pane — is an `Ok` variant with a
/// disposition, not an error.
///
/// A *parse* failure has no variant here on purpose. It never reached the
/// executor, so giving it one would mint a code no executor can produce; the
/// adapter renders `spec::ParseError` directly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ControlError {
    OrdinalNotFound {
        ordinal: u32,
    },
    NoTargetSelected,
    TargetGone,
    FlowNotFound {
        name: String,
    },
    FlowLocked {
        name: String,
        /// The run that holds the worktree, when it can be named — so a
        /// caller can say which run is in the way, or stop that one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held_by: Option<RunHandle>,
    },
    /// The flow will not run as written — the same static verdict
    /// `Validate Flow…` gives. Reported before dispatch so the phone is never
    /// told a run started that the desktop then refused in a toast.
    FlowRefused {
        name: String,
    },
    /// The flow is valid, but its start was refused for a reason outside
    /// the file — the worktree, an agent's launch, its host. A typed reason
    /// rather than the desktop's toast text: that text is localized and names
    /// local paths, and a tool result's values are fixed English.
    FlowNotStarted {
        name: String,
        reason: FlowNotStartedReason,
    },
    /// The flow declares profiles and the command named none. Runtime
    /// permission questions do not refuse a start; a profile is the only
    /// choice a start cannot make for itself.
    FlowNeedsInteraction {
        name: String,
    },
    /// The command named a profile the flow does not declare.
    FlowUnknownProfile {
        name: String,
        profile: String,
    },
    /// The values named for the flow's inputs do not satisfy its
    /// declarations. Reported before dispatch, like `FlowRefused`.
    FlowInputsRefused {
        name: String,
        problems: Vec<FlowInputProblem>,
    },
    /// The requested execution no longer owns this worktree.
    RunMismatch,
    /// No open worktree holds the flow run the handle names: it is not one
    /// this daruda knows, its directory is gone, or its worktree is closed.
    FlowRunNotFound,
    /// The flow run is there but cannot be picked up. Refused before the
    /// approval card, since no answer would make it resumable.
    FlowRunNotResumable {
        name: String,
        reason: NotResumableReason,
    },
    NoActiveLane,
    /// `[orchestrator] enabled = false` — nothing to hand the prompt to.
    OrchestratorDisabled,
    /// Switched on, but the settings name no runnable agent. A separate code
    /// from `Disabled` because the fix is a different one.
    OrchestratorUnresolvable,
    /// Configured and resolvable, but it would not come up. Deliberately does
    /// not carry the reason: it is an internal failure the log holds, not
    /// something the caller can act on.
    OrchestratorUnavailable,
    /// The user said no to a tool that creates something.
    ApprovalRefused,
    /// The card went unanswered. Silence is not consent; retrying or bypassing
    /// the approval is not permitted.
    ApprovalTimedOut,
    /// A worktree of the task's project already has the branch the task
    /// names checked out, so creating one for it at Start would fail.
    TaskBranchTaken,
    /// The agent has created as many worktrees as it may. Refused before the
    /// card, since there is nothing to ask about.
    AgentLimitReached,
    /// The addressed pane already holds as many queued prompts as it may.
    QueueFull,
    TargetReadOnly,
    /// The orchestrator addressed its own pane, which would make a turn that
    /// makes a turn.
    SelfTargetRefused,
    /// The worktree could not be created. Reported as its own code rather than
    /// as `TargetGone`, which would send the caller looking for a target that
    /// is there — the branch name, the base ref or the checkout path is the
    /// problem.
    ///
    /// `detail` carries git's own words (`LC_ALL=C`, so not the user's locale),
    /// because the caller here is usually a model whose only recovery is to
    /// change an argument and which cannot read the log. Without it, "creation
    /// failed" is indistinguishable from a refusal, and a model told only that
    /// invents reasons.
    LaneCreateFailed {
        detail: String,
    },
    /// The name is not a usable branch name. Refused by `guard_gated`, before
    /// the approval card, since a name git will reject is not worth a tap.
    ///
    /// A name that is *usable* but already taken by an existing branch is a
    /// different case and still costs a tap: recognising it needs a `git`
    /// call, which the pre-card guards are synchronous and so cannot make.
    /// That one comes back as [`Self::LaneCreateFailed`] with git's words.
    LaneNameInvalid,
    /// daruda could not ask the user — the Telegram bridge is off, unpaired,
    /// or has no token. Distinct from a refusal *and* from a timeout: nobody
    /// declined and nobody failed to answer, the question never went out.
    ApprovalUnavailable,
    /// Too many approval cards are already waiting. Retryable once the user
    /// has worked through them, unlike the refusals above.
    ApprovalsPending,
    /// Another worktree creation is already in flight for that repository.
    /// Two `git worktree add` runs against one repo can leave a half-created
    /// checkout, so the second one waits its turn rather than racing.
    LaneCreateBusy,
    TaskNotFound,
    /// Only a Backlog task starts; this one has run already.
    TaskNotBacklog,
    /// Only a running task stops.
    TaskNotRunning,
    /// No open window has the task's project, so it has nowhere to run.
    TaskProjectNotOpen,
    /// The task did not start. `detail` is what went wrong — git's words, or
    /// the reason the prompt never reached the pane — for the same reason
    /// [`Self::LaneCreateFailed`] carries git's.
    TaskStartFailed {
        detail: String,
    },
    TaskTitleEmpty,
    /// daruda could not record the task change; `detail` says why.
    TaskNotRecorded {
        detail: String,
    },
    /// The task has not run, or its run has not reported a session yet.
    TaskNoSession,
    /// The agent or account the task's run used is no longer configured.
    TaskAgentUnavailable,
    /// The agent an approval card named was removed before the work ran.
    /// Refused rather than opened under another agent the person never saw.
    AgentUnavailable,
    /// What an approval card described would now run otherwise: its chat's
    /// requested permission mode changed in settings, a task start's task
    /// was edited (where it runs, its title, prompt or flow), or the branch
    /// its worktree has checked out or its flow file changed, before the
    /// start read it.
    /// Refused before anything is created, since the person approved
    /// something that no longer exists; asking again shows the current one.
    ApprovalStale,
    /// [`Self::AgentUnavailable`], found after git had already made the
    /// worktree: `worktree` is registered with no chat in it. Its own code,
    /// because the recovery differs — a retry with the same name fails on
    /// the branch, while a chat can be opened in `worktree` as it is.
    AgentUnavailableWorktreeKept {
        worktree: LaneHandle,
    },
    /// [`Self::TaskStartFailed`] after git made the task's new worktree,
    /// which stays registered as `worktree`: the start failed later (the
    /// pane, the prompt's delivery, the flow's submission, a cancel landing
    /// meanwhile). Its own code for the reason `AgentUnavailableWorktreeKept`
    /// has one: the task's branch now exists, and `worktree` is where it is.
    TaskStartFailedWorktreeKept {
        worktree: LaneHandle,
        detail: String,
    },
    /// Git made a worktree at `path`, but its project or window closed before
    /// daruda registered it; `detail` says which. Unlike the kept variants
    /// there is no handle: the checkout stays on disk with its branch checked
    /// out and no daruda window lists it, so a retry with the same name fails
    /// on the branch and the path until `git worktree remove <path>` removes
    /// it (the branch stays). `git worktree prune` does not: it drops only
    /// worktrees whose directory is gone.
    WorktreeUnregistered {
        path: std::path::PathBuf,
        detail: String,
    },
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Diagnostic only — the user-facing wording lives in the adapters,
        // which run these through the app's `surface::strings`.
        match self {
            Self::OrdinalNotFound { ordinal } => write!(f, "no chat at {ordinal}"),
            Self::NoTargetSelected => write!(f, "no target selected"),
            Self::TargetGone => write!(f, "target no longer exists"),
            Self::FlowNotFound { name } => write!(f, "no flow named {name}"),
            Self::FlowLocked {
                name,
                held_by: None,
            } => write!(f, "flow already running: {name}"),
            Self::FlowLocked {
                name,
                held_by: Some(holder),
            } => write!(f, "flow already running: {name} (held by {holder})"),
            Self::FlowRefused { name } => write!(f, "flow will not run as written: {name}"),
            Self::FlowNotStarted { name, reason } => {
                write!(f, "flow did not start: {name}: {reason}")
            }
            Self::FlowNeedsInteraction { name } => {
                write!(f, "flow needs a profile named: {name}")
            }
            Self::FlowUnknownProfile { name, profile } => {
                write!(f, "flow {name} declares no profile {profile}")
            }
            Self::FlowInputsRefused { name, problems } => {
                write!(f, "flow {name} refused its inputs: ")?;
                for (ix, problem) in problems.iter().enumerate() {
                    if ix > 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{problem}")?;
                }
                Ok(())
            }
            Self::RunMismatch => write!(f, "the requested run no longer owns this worktree"),
            Self::FlowRunNotFound => write!(f, "no open worktree holds that flow run"),
            Self::FlowRunNotResumable { name, reason } => {
                write!(f, "flow run {name} cannot be resumed: {reason}")
            }
            Self::NoActiveLane => write!(f, "no active lane"),
            Self::OrchestratorDisabled => write!(f, "orchestrator is disabled"),
            Self::OrchestratorUnresolvable => write!(f, "orchestrator names no runnable agent"),
            Self::OrchestratorUnavailable => write!(f, "orchestrator would not start"),
            Self::ApprovalRefused => write!(f, "the user refused"),
            Self::ApprovalTimedOut => write!(
                f,
                "the approval went unanswered; silence is not consent. Do not retry or bypass the approval"
            ),
            Self::TaskBranchTaken => {
                write!(
                    f,
                    "another worktree already has the task's branch checked out"
                )
            }
            Self::AgentLimitReached => write!(f, "agent worktree budget spent"),
            Self::QueueFull => write!(f, "prompt queue full"),
            Self::TargetReadOnly => write!(f, "chat is read-only"),
            Self::SelfTargetRefused => write!(f, "an agent may not prompt itself"),
            Self::LaneCreateFailed { detail } => {
                write!(f, "worktree creation failed: {detail}")
            }
            Self::LaneNameInvalid => write!(f, "not a usable branch name"),
            Self::ApprovalUnavailable => write!(f, "no way to ask the user"),
            Self::ApprovalsPending => write!(f, "too many approvals already waiting"),
            Self::LaneCreateBusy => write!(f, "a worktree is already being created there"),
            Self::TaskNotFound => write!(f, "no such task"),
            Self::TaskNotBacklog => write!(f, "task has already run"),
            Self::TaskNotRunning => write!(f, "task is not running"),
            Self::TaskProjectNotOpen => write!(f, "task's project is not open"),
            Self::TaskStartFailed { detail } => write!(f, "task did not start: {detail}"),
            Self::TaskTitleEmpty => write!(f, "task title is empty"),
            Self::TaskNotRecorded { detail } => write!(f, "task change was not recorded: {detail}"),
            Self::TaskNoSession => write!(f, "task has no session to open"),
            Self::TaskAgentUnavailable => write!(f, "task's agent is no longer configured"),
            Self::AgentUnavailable => {
                write!(f, "the agent the approval named is no longer configured")
            }
            Self::ApprovalStale => write!(
                f,
                "what the approval described (the agent, its permission mode, or the task it starts) changed before it ran; nothing was created. Ask again"
            ),
            Self::AgentUnavailableWorktreeKept { .. } => write!(
                f,
                "the agent the approval named is no longer configured; the worktree was created and kept with no chat in it"
            ),
            Self::TaskStartFailedWorktreeKept { detail, .. } => write!(
                f,
                "task did not start: {detail}; its worktree was created and kept"
            ),
            Self::WorktreeUnregistered { path, detail } => write!(
                f,
                "the worktree at {} was created but not registered: {detail}; \
                 remove it with `git worktree remove` before reusing its branch",
                path.display()
            ),
        }
    }
}
