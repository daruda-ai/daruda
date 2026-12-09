//! Lane / project directory availability recompute + the single write
//! site that flips a lane's [`LaneAvailability`].
//!
//! A lane (or project) root can vanish or become unreadable between
//! sessions. These setters classify the live filesystem and stamp the
//! runtime flag so the read side (file-tree scan, watcher, PTY spawn)
//! short-circuits instead of spamming directory-read errors. The flag
//! is never serialized — it is rebuilt on restore, on activation, and
//! whenever a root load fails.

use std::path::PathBuf;

use daruda_store::project::{LaneRef, ProjectId};

use crate::lane::availability::{LaneAvailability, classify_dir};

use super::Workspace;

impl Workspace {
    /// Single write site for a lane's availability. No-op when the ref
    /// no longer resolves (lane removed between schedule and apply).
    pub(in crate::workspace) fn set_lane_availability(&mut self, r: LaneRef, a: LaneAvailability) {
        if let Some(l) = self.lane_for_mut(r) {
            l.availability = a;
        }
    }

    /// Single write site for a project's availability. No-op when the
    /// id no longer resolves (project closed between schedule and apply).
    pub(in crate::workspace) fn set_project_availability(
        &mut self,
        id: ProjectId,
        a: LaneAvailability,
    ) {
        if let Some(p) = self.project_for_mut(id) {
            p.availability = a;
        }
    }

    /// Re-classify one lane's root *and* its owning project's root against
    /// the live filesystem. The coupling is intentional: every
    /// `activate_lane` calls this, and the project header must reflect the
    /// live filesystem too. Paths are collected before mutating so no
    /// immutable borrow is held while calling the `&mut self` setters.
    pub(in crate::workspace) fn recompute_availability_for(&mut self, r: LaneRef) {
        let lane_path = self.lane_for(r).map(|l| l.path.clone());
        let project_root = self.project_for(r.project).map(|p| p.root.clone());

        if let Some(path) = lane_path {
            let a = classify_dir(&path);
            self.set_lane_availability(r, a);
        }
        if let Some(root) = project_root {
            let a = classify_dir(&root);
            self.set_project_availability(r.project, a);
        }
    }

    /// Re-classify every project root and every lane root. Run on
    /// restore (the persisted set may reference directories that no
    /// longer exist) so the read side has correct flags before the
    /// pane-rebuild loop touches any path.
    pub(in crate::workspace) fn recompute_availability(&mut self) {
        // Collect refs + paths first; the classify + setters below take
        // `&mut self`, so we cannot hold a borrow of `self.projects`.
        let mut lane_targets: Vec<(LaneRef, PathBuf)> = Vec::new();
        let mut project_targets: Vec<(ProjectId, PathBuf)> = Vec::new();
        for project in &self.projects {
            project_targets.push((project.id, project.root.clone()));
            for lane in &project.lanes {
                let r = LaneRef {
                    project: project.id,
                    lane: lane.id,
                };
                lane_targets.push((r, lane.path.clone()));
            }
        }
        for (r, path) in lane_targets {
            let a = classify_dir(&path);
            self.set_lane_availability(r, a);
        }
        for (id, root) in project_targets {
            let a = classify_dir(&root);
            self.set_project_availability(id, a);
        }
    }
}

#[cfg(test)]
mod tests;
