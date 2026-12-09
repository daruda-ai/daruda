//! Restore phase: hydrate the saved projects and resolve the lane the
//! window comes back on.

use daruda_store::project::{ProjectState, WorkspaceState};
use gpui::Context;

use crate::workspace::Workspace;
use crate::workspace::persistence::anchor_lane_paths_to_project_root;

impl Workspace {
    /// Mint dense runtime ids `0..N` for the hydrated projects; the
    /// counter advances past the highest minted id — same monotonic
    /// invariant `add_project` enforces.
    pub(super) fn hydrate_projects(
        &mut self,
        workspace: &WorkspaceState,
        project_states: &[ProjectState],
        cx: &mut Context<Self>,
    ) {
        let git = crate::git_host::GitHost::global(cx);
        self.projects = project_states
            .iter()
            .enumerate()
            .map(|(idx, ps)| {
                let runtime_id = idx as daruda_store::project::ProjectId;
                let ov = workspace
                    .project_overrides
                    .get(&ps.uuid)
                    .cloned()
                    .unwrap_or_default();
                let mut p = crate::project::Project::from_disk(runtime_id, ps, &ov, git.as_ref());
                let root = p.root.clone();
                anchor_lane_paths_to_project_root(&mut p.lanes, &root);
                p
            })
            .collect();
        self.project_id_mint =
            crate::workspace::project_ops::ProjectIds::after(self.projects.len());
    }

    /// Project persisted (ProjectUuid, LaneId) onto the runtime
    /// `LaneRef` via the UUID → runtime `ProjectId` mapping.
    pub(super) fn requested_active_ref(
        &self,
        workspace: &WorkspaceState,
    ) -> daruda_store::project::LaneRef {
        match (workspace.active_project, workspace.active_lane) {
            (Some(p_uuid), Some(wt_id)) => self
                .projects
                .by_uuid(p_uuid)
                .map(|p| daruda_store::project::LaneRef {
                    project: p.id,
                    lane: wt_id,
                })
                .unwrap_or_default(),
            _ => daruda_store::project::LaneRef::default(),
        }
    }

    /// Pick the right (project, lane) when restoring. Falls back
    /// through: requested pair → project's `last_active_lane_id` →
    /// project's first lane → workspace's first project's first
    /// lane → default `LaneRef`.
    pub(super) fn resolve_active(
        &self,
        requested: daruda_store::project::LaneRef,
    ) -> daruda_store::project::LaneRef {
        if let Some(project) = self.projects.get(requested.project) {
            if project.lanes.iter().any(|w| w.id == requested.lane) {
                return requested;
            }
            if project
                .lanes
                .iter()
                .any(|w| w.id == project.last_active_lane_id)
            {
                return daruda_store::project::LaneRef {
                    project: project.id,
                    lane: project.last_active_lane_id,
                };
            }
            if let Some(first) = project.lanes.first() {
                return daruda_store::project::LaneRef {
                    project: project.id,
                    lane: first.id,
                };
            }
        }
        if let Some(first_project) = self.projects.first()
            && let Some(first_lane) = first_project.lanes.first()
        {
            return daruda_store::project::LaneRef {
                project: first_project.id,
                lane: first_lane.id,
            };
        }
        daruda_store::project::LaneRef::default()
    }
}
