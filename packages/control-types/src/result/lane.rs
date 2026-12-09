//! A worktree as the control surface addresses and lists it.

use serde::{Deserialize, Serialize};

/// A worktree, addressed across the whole process.
///
/// Window-qualified for the reason [`PaneRef`](crate::PaneRef) is: `ProjectId` and `LaneId`
/// are monotonic *per workspace*, so `{ project: 0, lane: 0 }` exists in every
/// open window. Without the uuid, two windows holding the same repository
/// produce listing rows a caller cannot tell apart — and a command built from
/// one of them would reach both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LaneHandle {
    pub workspace: daruda_store::project::WorkspaceUuid,
    pub project: daruda_store::project::ProjectId,
    /// Named `worktree` on the wire, matching what daruda has always
    /// persisted and what [`daruda_store::project::LaneRef`] serializes.
    #[serde(rename = "worktree", alias = "lane")]
    pub lane: daruda_store::project::LaneId,
}

impl LaneHandle {
    /// The window-local half, for a caller that has already resolved which
    /// workspace this names.
    pub fn lane_ref(self) -> daruda_store::project::LaneRef {
        daruda_store::project::LaneRef {
            project: self.project,
            lane: self.lane,
        }
    }

    /// Qualify a window-local ref with the workspace that owns it.
    pub fn new(
        workspace: daruda_store::project::WorkspaceUuid,
        target: daruda_store::project::LaneRef,
    ) -> Self {
        Self {
            workspace,
            project: target.project,
            lane: target.lane,
        }
    }
}

/// One worktree, as `daruda_worktree_list` reports it.
///
/// Carries the handle plus enough context to choose between rows without a
/// second call: which project it belongs to, whether it is the one on screen,
/// and how many chats are already in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneEntry {
    pub target: LaneHandle,
    /// Display name of the owning project.
    pub project: String,
    pub name: String,
    pub is_active: bool,
    /// Open agent-chat panes in this worktree.
    pub chats: u32,
}
