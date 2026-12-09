use std::path::PathBuf;

use gpui::TestAppContext;

use super::*;

fn draft(branch: &str, location: DraftLocation) -> TaskDraft {
    TaskDraft {
        title: " Fix login ".into(),
        prompt: "p".into(),
        notes: "n".into(),
        branch: branch.into(),
        location,
        flow: None,
    }
}

fn new_worktree() -> DraftLocation {
    DraftLocation::NewWorktree {
        base: Some(PathBuf::from("/base")),
    }
}

/// A project with one git lane on `main`, and that lane's path.
fn workspace_with_a_main_lane(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    gpui::Entity<Workspace>,
    ProjectUuid,
    PathBuf,
) {
    let root = tempfile::tempdir().expect("tempdir");
    let project = daruda_store::project::Project::from_path(root.path());
    let (_window, ws) = crate::workspace::tests::build_workspace_with(
        cx,
        &daruda_config::Config::default(),
        Some(project),
    );
    let (uuid, path) = ws.update(cx, |ws, _| {
        let id = ws.alloc_id();
        let path = root.path().join("main-lane");
        let project = ws.project_for_mut(ws.active.project).expect("project");
        project.lanes.push(crate::lane::Lane::git(
            id,
            path.clone(),
            Some("main".into()),
            path.clone(),
            path.clone(),
            0,
        ));
        (project.uuid, path)
    });
    (root, ws, uuid, path)
}

#[gpui::test]
fn a_new_worktree_draft_keeps_its_branch_base_and_fields(cx: &mut TestAppContext) {
    let (_root, ws, project, _) = workspace_with_a_main_lane(cx);
    ws.read_with(cx, |ws, _| {
        let spec = ws
            .task_spec_from(project, draft(" feat/x ", new_worktree()))
            .expect("valid");
        assert_eq!(spec.title, "Fix login");
        assert_eq!(spec.branch_name, "feat/x");
        assert_eq!(spec.run_in, TaskRunIn::NewWorktree);
        assert_eq!(spec.base_worktree_path, Some(PathBuf::from("/base")));
        assert_eq!(spec.notes, "n");
        let default = ws
            .task_spec_from(project, draft("", new_worktree()))
            .expect("an empty branch is the default");
        assert_eq!(
            default.branch_name,
            daruda_store::tasks::branch_name_for(&default.id)
        );
    });
}

#[gpui::test]
fn a_new_worktree_draft_refuses_what_git_would(cx: &mut TestAppContext) {
    let (_root, ws, project, _) = workspace_with_a_main_lane(cx);
    ws.read_with(cx, |ws, _| {
        assert_eq!(
            ws.task_spec_from(project, draft("a..b", new_worktree())),
            Err(DraftError::BranchInvalid)
        );
        assert_eq!(
            ws.task_spec_from(project, draft("main", new_worktree())),
            Err(DraftError::BranchTaken)
        );
        let mut empty = draft("", new_worktree());
        empty.title = "  ".into();
        assert_eq!(
            ws.task_spec_from(project, empty),
            Err(DraftError::TitleEmpty)
        );
        assert_eq!(
            ws.task_spec_from(ProjectUuid::new(), draft("", new_worktree())),
            Err(DraftError::ProjectNotOpen)
        );
    });
}

/// An existing lane has its own branch: the draft neither creates one
/// nor branches from a base, so a taken branch is no refusal there.
#[gpui::test]
fn an_existing_lane_draft_needs_a_lane_of_the_project(cx: &mut TestAppContext) {
    let (_root, ws, project, lane) = workspace_with_a_main_lane(cx);
    ws.read_with(cx, |ws, _| {
        let spec = ws
            .task_spec_from(
                project,
                draft("main", DraftLocation::ExistingLane(lane.clone())),
            )
            .expect("a lane of the project");
        assert_eq!(spec.run_in, TaskRunIn::ExistingLane { path: lane });
        assert_eq!(spec.base_worktree_path, None);
        assert_eq!(
            spec.branch_name,
            daruda_store::tasks::branch_name_for(&spec.id),
            "the typed branch is not kept for a lane that has its own"
        );
        assert_eq!(
            ws.task_spec_from(
                project,
                draft("", DraftLocation::ExistingLane(PathBuf::from("/elsewhere")))
            ),
            Err(DraftError::LaneNotInProject)
        );
    });
}
