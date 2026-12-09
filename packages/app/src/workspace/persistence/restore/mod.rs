//! Restore side of workspace persistence: `restore_from_disk`, which runs
//! its phases in order — workspace chrome, project hydration and the active
//! lane (`projects`), then every lane's runtime (`lanes`).

use std::collections::BTreeMap;

use daruda_store::observability::error_report::ErrorReport;
use daruda_store::observability::log_writer::LogWriter;
use daruda_store::project::{ProjectState, WorkspaceState};
use gpui::{Context, Window};

use crate::workspace::Workspace;

mod chrome;
mod lanes;
mod projects;

impl Workspace {
    /// Restore from the UUID-keyed disk shape (from
    /// [`Workspace::snapshot_for_disk`]). Rebuilds every project's lanes,
    /// dock open/size, font settings, and the full tab / split-tree
    /// layout; each restored leaf starts at its serialized cwd. On any
    /// pane spawn failure, aborts and surfaces the error. Each runtime
    /// [`crate::project::Project`] is hydrated from its `ProjectState` +
    /// `ProjectOverride`; runtime `ProjectId`s are minted dense `0..N` in
    /// `project_states` iteration order.
    pub(crate) fn restore_from_disk(
        &mut self,
        workspace: &WorkspaceState,
        project_states: &[ProjectState],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_usage
            .usage_by_account
            .restore_session_titles(workspace.session_titles.clone());
        let terminal_snapshots = self.load_terminal_snapshots_or_log(workspace);
        self.restore_workspace_chrome(workspace, window, cx);

        // Empty workspace — the Landing state. Everything above (geometry,
        // docks, uuid, open policy) has already been adopted, which is what
        // makes it worth persisting; there is simply nothing to hydrate, so
        // keep whatever `new_with_project` bootstrapped.
        if project_states.is_empty() {
            self.main_area.request_resize();
            return;
        }

        self.hydrate_projects(workspace, project_states, cx);

        // Classify every project / lane root against the filesystem before
        // the pane-rebuild loop. The persisted set may reference gone
        // directories; stamping `availability` here lets the skip below and
        // the read side (file-tree scan, watcher, PTY spawn) short-circuit
        // instead of spamming directory-read errors.
        self.recompute_availability();

        // Re-detect each git project's `default_branch` and update if it
        // drifted; backfills legacy `None` state. Async on the background
        // executor (persisted value stands until it completes). Placed
        // before the pane-rebuild loop so it fires even if a later step
        // early-returns.
        self.reconcile_project_default_branches(cx);
        // Heal any project persisted while its lanes were still the
        // construction placeholder (app died before async discovery
        // returned). Same async upgrade pass as fresh-open.
        self.reconcile_bootstrapped_lanes(cx);

        let requested = self.requested_active_ref(workspace);
        self.active = self.resolve_active(requested);

        // Drop every bootstrapped runtime; rebuild each lane's runtime
        // from its `SerializedLane` tab lists. The active entry is
        // re-seeded after the loop so the "active runtime always present"
        // invariant holds even if the active lane was skipped.
        self.forget_runtime_panes(|_| true, window, cx);
        self.main_area.runtimes.clear();
        self.main_area.activity_counter.clear();

        let active_focus =
            self.restore_lane_runtimes(workspace, project_states, &terminal_snapshots, window, cx);

        self.refresh_task_worktrees(cx);
        // After the runtimes, so the editor's id is minted past every pane's.
        if let Some(target) = &workspace.task_detail {
            self.restore_task_detail(target, window, cx);
        }
        if let Some(target) = &workspace.flow_detail {
            self.restore_flow_detail(target, window, cx);
        }

        // Invariant: the active lane's runtime must exist before any
        // `active_runtime()` read below. The active lane may have been
        // skipped (unavailable) or absent from disk — seed an empty entry
        // so the tail never panics.
        self.main_area.runtimes.entry(self.active).or_default();

        // Before the empty-tabs return: tabs still open beside an emptied
        // lane are restored and shown, and read what they show.
        self.load_pending_file_panes(cx);
        self.read_unread_pr_pane(cx);

        if self.active_runtime().tabs.is_empty() {
            // An empty active lane is a first-class state: restore never
            // auto-seeds a shell. The main area renders the empty-state and
            // the user opens content from there, so an emptied lane
            // round-trips across restart instead of springing a fresh tab.
            return;
        }

        if let Some(focus) = active_focus {
            self.focus_restored_pane(focus, window, cx);
        }
        self.main_area.request_resize();

        if self.docks.left_view == daruda_store::project::LeftDockView::GitChanges {
            let target = self.active;
            self.refresh_git_status(target, cx);
        }

        cx.notify();
    }

    /// The saved terminal output, keyed by saved pane id. An unreadable
    /// file is logged and restores no output rather than failing the restore.
    fn load_terminal_snapshots_or_log(&self, workspace: &WorkspaceState) -> BTreeMap<u64, String> {
        self.workspace_store
            .load_terminal_snapshots(workspace.uuid)
            .unwrap_or_else(|error| {
                LogWriter::log(
                    ErrorReport::new("Failed to load terminal output snapshots")
                        .from_error(&error)
                        .at(file!(), line!())
                        .build(),
                );
                Default::default()
            })
    }
}
