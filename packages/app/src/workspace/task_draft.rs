//! A new task's definition, assembled once for every caller that creates one.
//!
//! The Task editor and the control surface both create tasks. Assembling the
//! spec in one place keeps them refusing the same branch and the same lane:
//! a task the orchestrator adds must not run somewhere the form would refuse.

use std::path::PathBuf;

use chrono::Utc;
use daruda_store::project::{LaneKind, ProjectUuid};
use daruda_store::tasks::{TaskFlow, TaskRunIn, TaskSpec};

use crate::workspace::Workspace;

/// What a caller asks for, before it is checked against the project.
#[derive(Clone, Debug)]
pub(in crate::workspace) struct TaskDraft {
    pub title: String,
    pub prompt: String,
    pub notes: String,
    /// As typed. Empty keeps the task's default `task-<id>` branch.
    pub branch: String,
    pub location: DraftLocation,
    /// Runs as this flow instead of as one agent.
    pub flow: Option<TaskFlow>,
}

/// Where a drafted task runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum DraftLocation {
    /// A worktree Start creates, branched from `base` when one is named.
    NewWorktree { base: Option<PathBuf> },
    /// A lane already registered in the task's project.
    ExistingLane(PathBuf),
}

/// Where a task runs, once checked: no base for an existing lane, and a
/// branch only when one was named for a worktree Start creates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct TaskPlacement {
    pub run_in: TaskRunIn,
    pub base: Option<PathBuf>,
    pub branch: Option<String>,
}

/// Why a draft cannot become a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum DraftError {
    /// The task's flow cannot run as the task describes it.
    Flow(crate::workspace::task_flow::TaskFlowProblem),
    TitleEmpty,
    /// The project is not open in this window.
    ProjectNotOpen,
    /// The lane is not one of the project's, so the task would point at a
    /// repository it does not belong to.
    LaneNotInProject,
    /// The branch breaks a git ref-name rule.
    BranchInvalid,
    /// A lane of the project already checks the branch out, so
    /// `git worktree add -b` would refuse it at Start.
    BranchTaken,
}

impl Workspace {
    /// The spec a new task in `project` is created with.
    ///
    /// The branch is checked only for a worktree Start creates: an existing
    /// lane keeps the branch it has, so its draft takes neither the typed
    /// branch nor a base — a branch nobody was shown must not be created if
    /// the task is later moved to a new worktree.
    pub(in crate::workspace) fn task_spec_from(
        &self,
        project: ProjectUuid,
        draft: TaskDraft,
    ) -> Result<TaskSpec, DraftError> {
        let title = draft.title.trim();
        if title.is_empty() {
            return Err(DraftError::TitleEmpty);
        }
        let placement = self.task_placement(project, draft.location, &draft.branch)?;
        if let Some(flow) = &draft.flow {
            self.resolve_task_flow(project, &placement.run_in, placement.base.as_deref(), flow)
                .map_err(DraftError::Flow)?;
        }
        let mut spec = TaskSpec::new(
            project,
            title.to_owned(),
            draft.prompt,
            placement.base,
            Utc::now(),
        );
        if let Some(branch) = placement.branch {
            spec.branch_name = branch;
        }
        spec.run_in = placement.run_in;
        spec.notes = draft.notes;
        spec.flow = draft.flow;
        Ok(spec)
    }

    /// Where a task of `project` runs and on which branch, checked as every
    /// caller that places one must check it — creating a task and editing a
    /// task that has not started alike.
    pub(in crate::workspace) fn task_placement(
        &self,
        project: ProjectUuid,
        location: DraftLocation,
        branch: &str,
    ) -> Result<TaskPlacement, DraftError> {
        let lanes = self
            .project_by_uuid(project)
            .map(|p| p.lanes.as_slice())
            .ok_or(DraftError::ProjectNotOpen)?;
        Ok(match location {
            DraftLocation::NewWorktree { base } => {
                let branch = match daruda_core::git::validate_branch_name(branch) {
                    Ok(name) if branch_checked_out(lanes, name) => {
                        return Err(DraftError::BranchTaken);
                    }
                    Ok(name) => Some(name.to_owned()),
                    Err(daruda_core::git::BranchNameRule::Empty) => None,
                    Err(_) => return Err(DraftError::BranchInvalid),
                };
                TaskPlacement {
                    run_in: TaskRunIn::NewWorktree,
                    base,
                    branch,
                }
            }
            DraftLocation::ExistingLane(path) => {
                if !lanes
                    .iter()
                    .any(|lane| daruda_core::path::same_path(&lane.path, &path))
                {
                    return Err(DraftError::LaneNotInProject);
                }
                TaskPlacement {
                    run_in: TaskRunIn::ExistingLane { path },
                    base: None,
                    branch: None,
                }
            }
        })
    }

    /// Whether a lane of `project` already checks out `branch`.
    pub(in crate::workspace) fn task_branch_checked_out(
        &self,
        project: Option<ProjectUuid>,
        branch: &str,
    ) -> bool {
        project
            .and_then(|uuid| self.project_by_uuid(uuid))
            .is_some_and(|p| branch_checked_out(&p.lanes, branch))
    }
}

fn branch_checked_out(lanes: &[crate::lane::Lane], branch: &str) -> bool {
    lanes
        .iter()
        .any(|lane| matches!(&lane.kind, LaneKind::Git { branch: Some(b), .. } if b == branch))
}

#[cfg(test)]
mod tests;
