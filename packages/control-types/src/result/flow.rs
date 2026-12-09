//! What a flow command answers with, and why a flow did not start or resume.

use serde::{Deserialize, Serialize};

use super::LaneHandle;

/// Which of the three flow directories a name resolved to. Mirrors
/// the app's `workspace::flow::paths::FlowOrigin`, private to the workspace;
/// the single conversion is `map_origin` in the app's `workspace::control::flow_ops`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowOriginKind {
    Repo,
    Project,
    Global,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowEntry {
    /// The file name as it is on disk, so an answer can say which of two
    /// same-stem files (`ship.yaml` / `ship.yml`) it means.
    pub name: String,
    pub origin: FlowOriginKind,
    /// The worktree this flow belongs to.
    ///
    /// A flow is lane-scoped and every open window contributes its active
    /// worktree's set, so a bare name does not say *where* it would run. Two
    /// windows on different repositories can both offer `ship.yaml` and mean
    /// different things.
    pub lane: LaneHandle,
    /// The profiles the file declares, in the order the desktop offers them.
    /// A flow that declares any runs only with one of them named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    /// The inputs the file declares, in the order the desktop offers them.
    /// A run names values for them; a required one with no default has to
    /// be named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<FlowInputEntry>,
}

/// One declared input of a flow, as a caller needs it to name a value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowInputEntry {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FlowInputKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// The default as the text a template would render.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// The values a `choice` input allows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// What a value of a flow input may be. Mirrors the engine's `InputType`;
/// the single conversion lives in the app's `workspace::control::flow_ops`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowInputKind {
    String,
    Number,
    Boolean,
    Choice,
}

/// One input value a flow start refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowInputProblem {
    pub input: String,
    pub problem: FlowInputProblemKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowInputProblemKind {
    /// Required, with no default, and no value was named.
    Missing,
    /// The flow declares no input by that name.
    NotDeclared,
    /// The value does not fit the input's type or choices.
    Invalid,
}

impl std::fmt::Display for FlowInputProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let input = &self.input;
        match self.problem {
            FlowInputProblemKind::Missing => write!(f, "{input} is required"),
            FlowInputProblemKind::NotDeclared => write!(f, "{input} is not declared"),
            FlowInputProblemKind::Invalid => write!(f, "{input} has a value its type refuses"),
        }
    }
}

/// One problem a flow check found, in the engine's fixed English.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowIssue {
    /// The node it is about; `None` for the file or the worktree as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub message: String,
}

/// Why a valid flow did not start, for
/// [`ControlError::FlowNotStarted`](super::ControlError::FlowNotStarted).
///
/// Carries only values that read the same in every locale: the agent is the
/// name the flow file and the settings use. Paths and OS error text stay in
/// the desktop's log, since this answer also reaches an MCP caller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FlowNotStartedReason {
    /// The window has no active worktree to run in.
    NoLane,
    /// The worktree's path would not resolve.
    LaneUnresolvable,
    /// The worktree runs its agents on another machine.
    RemoteLane { agent: String },
    /// An agent's launch configuration cannot produce a command.
    AgentLaunchRefused { agent: String },
    /// An agent's session host holds a value the launch cannot quote.
    SessionHostUnusable { agent: String },
    /// The flow file could not be read.
    ReadFailed,
    /// The run cannot be resumed from what it left behind.
    ResumeRefused,
}

impl std::fmt::Display for FlowNotStartedReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoLane => write!(f, "no active worktree"),
            Self::LaneUnresolvable => write!(f, "worktree path does not resolve"),
            Self::RemoteLane { agent } => write!(f, "worktree is remote for agent {agent}"),
            Self::AgentLaunchRefused { agent } => write!(f, "agent {agent} cannot launch"),
            Self::SessionHostUnusable { agent } => {
                write!(f, "session host of agent {agent} is unusable")
            }
            Self::ReadFailed => write!(f, "flow file could not be read"),
            Self::ResumeRefused => write!(f, "run cannot be resumed"),
        }
    }
}

/// Why a located flow run cannot be picked up, for
/// [`ControlError::FlowRunNotResumable`](super::ControlError::FlowRunNotResumable).
/// Only a run that stopped without deciding to can be: the engine's
/// `resume::is_resumable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotResumableReason {
    /// It is still running here.
    Running,
    /// It ended on its own terms: completed, failed or stopped by someone.
    Ended,
    /// It stopped before its first node; there is nothing to continue, so
    /// the flow has to be started again.
    NeverStarted,
    /// What it left does not show it was interrupted.
    Unknown,
}

impl std::fmt::Display for NotResumableReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Running => write!(f, "it is still running"),
            Self::Ended => write!(f, "it already ended"),
            Self::NeverStarted => write!(f, "it stopped before its first node"),
            Self::Unknown => write!(f, "nothing shows it was interrupted"),
        }
    }
}
