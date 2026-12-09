//! What a control command answers with.
//!
//! Carries data, never rendered sentences: an adapter for a human runs these
//! through the app's `surface::strings`, an adapter for an agent serializes them
//! as-is. A rendered string here would force one of those two to un-render it.
//!
//! GPUI-free.

mod chat;
mod error;
mod flow;
mod lane;
mod task;

use serde::{Deserialize, Serialize};

pub use chat::{
    Activity, AskDisposition, BriefSummary, ChatSummary, Health, InterruptCause, LaneGroup,
    Listing, PaneAnswer, ProjectGroup, SendDisposition, StopDisposition, WindowGroup,
    ask_disposition,
};
pub use error::ControlError;
pub use flow::{
    FlowEntry, FlowInputEntry, FlowInputKind, FlowInputProblem, FlowInputProblemKind, FlowIssue,
    FlowNotStartedReason, FlowOriginKind, NotResumableReason,
};
pub use lane::{LaneEntry, LaneHandle};
pub use task::{TaskEntry, TaskProject, TaskStatus};

use crate::{PaneRef, runs::RunHandle};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlResult {
    Listing(Listing),
    /// `None` = the selection was cleared.
    Selected {
        target: Option<ChatSummary>,
    },
    Sent {
        target: PaneRef,
        disposition: SendDisposition,
    },
    Stopped {
        target: PaneRef,
        disposition: StopDisposition,
    },
    /// A struct variant, not a newtype: `#[serde(tag = "kind")]` cannot
    /// serialize a tagged newtype wrapping a sequence, and this type's whole
    /// purpose is to be serialized by an adapter that speaks to a machine.
    FlowList {
        flows: Vec<FlowEntry>,
    },
    /// The start was *requested* and nothing refused it — not that the run is
    /// under way. The engine takes its lock inside the worker thread it was
    /// just handed, so a run another process locks in between still fails, and
    /// reports that failure asynchronously. Naming this `FlowStarted` would
    /// promise something the caller cannot know yet.
    FlowStarting {
        handle: RunHandle,
        name: String,
        origin: FlowOriginKind,
        /// Which worktree it started in. The command names no target, so this
        /// is the only place the answer says where the run landed.
        lane: LaneHandle,
    },
    /// What a flow check found. Empty `issues` means the text would run in
    /// `lane` as written.
    FlowValidated {
        lane: LaneHandle,
        issues: Vec<FlowIssue>,
    },
    /// An interrupted run was handed back to the engine under its own id, so
    /// `handle` is the one the caller already held. Requested, like
    /// [`Self::FlowStarting`]: the end arrives as a notice, as for any start.
    FlowResuming {
        handle: RunHandle,
        /// What the run calls itself: its flow's name, else its run id.
        name: String,
        lane: LaneHandle,
    },
    /// A run the caller asked to end. `AlreadyIdle` is an `Ok`: nothing was
    /// running, which is the state a stop was asking for.
    FlowStopped {
        lane: LaneHandle,
        disposition: StopDisposition,
    },
    Brief(BriefSummary),
    /// `/daruda` was accepted. The reply arrives later from the orchestrator
    /// pane.
    Accepted {
        disposition: AskDisposition,
    },
    LaneListing {
        lanes: Vec<LaneEntry>,
    },
    /// A worktree and the chat pane that came with it — both handles, so the
    /// caller can talk to the new agent without listing again.
    LaneCreated {
        target: LaneHandle,
        chat: PaneRef,
        /// The agent the chat actually opened under. Reported because it need
        /// not be the one asked for: an id the catalog does not hold resolves
        /// to the default, and without this the caller cannot tell.
        agent: String,
    },
    ChatCreated {
        target: PaneRef,
        /// As [`Self::LaneCreated::agent`].
        agent: String,
    },
    /// A prompt sent with the reply waited for. Distinct from `Sent`, which
    /// reports only that a prompt went out.
    Answer {
        target: PaneRef,
        answer: PaneAnswer,
    },
    /// What one chat's agent last said, bounded by
    /// [`crate::agent_text::bound_agent_text`].
    ///
    /// `None` is a pane whose transcript holds no assistant text — a turn that
    /// was all tool calls, or a session that has not answered yet. A distinct
    /// answer from an empty string, which would read as "it said nothing" when
    /// the truth is "it has not said anything *yet*".
    Transcript {
        target: PaneRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    TaskList {
        tasks: Vec<TaskEntry>,
    },
    TaskCreated {
        task: String,
    },
    /// The phone's start was accepted; its outcome follows as a message of
    /// its own, since a reply to a text command cannot wait for git.
    TaskStarting {
        task: String,
        title: String,
    },
    /// The task is running: in `lane`, and in `chat` when it runs as an
    /// agent chat. A task run as a flow has no chat to address.
    TaskStarted {
        handle: RunHandle,
        task: String,
        lane: LaneHandle,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat: Option<PaneRef>,
    },
    TaskStopped {
        task: String,
    },
    TaskOpened {
        task: String,
        chat: PaneRef,
    },
}

pub type ControlOutcome = Result<ControlResult, ControlError>;
