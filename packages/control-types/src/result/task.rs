//! A task as the control surface lists it.

use serde::{Deserialize, Serialize};

/// Where a task stands, in the words the Tasks UI uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Backlog,
    Preparing,
    Dispatching,
    Running,
    Done,
    Error,
    Cancelled,
    /// The prompt never reached the agent.
    Undelivered,
    /// The run was stopped before it finished.
    Interrupted,
}

impl TaskStatus {
    pub fn of(lifecycle: &daruda_store::tasks::Lifecycle) -> Self {
        use daruda_store::tasks::LifecycleKind as K;
        match lifecycle.kind() {
            K::Backlog => Self::Backlog,
            K::Preparing => Self::Preparing,
            K::Dispatching => Self::Dispatching,
            K::Running => Self::Running,
            K::Done => Self::Done,
            K::Error => Self::Error,
            K::Cancelled => Self::Cancelled,
            K::Undelivered => Self::Undelivered,
            K::Interrupted => Self::Interrupted,
        }
    }
}

/// The project a task belongs to, as an open window holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskProject {
    pub workspace: daruda_store::project::WorkspaceUuid,
    pub project: daruda_store::project::ProjectId,
    pub name: String,
}

/// One task. `task` is its id, the handle every task tool takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskEntry {
    pub task: String,
    pub title: String,
    pub status: TaskStatus,
    /// `None` when no open window has the task's project, which is also
    /// when it cannot be started or opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<TaskProject>,
}
