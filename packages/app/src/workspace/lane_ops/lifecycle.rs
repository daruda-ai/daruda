//! Lane create / remove: validation, the post-git finalize steps, lane-id
//! allocation, and the create / merge / remove modal openers.

use crate::runs::RunsHost;
use daruda_store::project::{LaneId, LaneRef, ProjectId};
use gpui::{Context, Window};

use super::{CreateWorktreePlan, FinalizeError, RemoveWorktreePlan, git_repo_root_of};
use crate::lane::availability::LaneAvailability;
use crate::workspace::LaneRuntime;
use crate::workspace::Workspace;
use crate::workspace::main_area::pane;
use crate::workspace::main_area::pane_tree::PaneId;

impl Workspace {
    /// True when the target lane can be removed via `git worktree
    /// remove`. Main lanes (checkout at `repo_root`) and the
    /// default non-git stand-in are non-removable.
    pub(in crate::workspace) fn lane_removable(wt: &crate::lane::Lane) -> bool {
        match &wt.kind {
            daruda_store::project::LaneKind::Git { .. } => !wt.is_main,
            daruda_store::project::LaneKind::Default => false,
        }
    }

    /// Validate that `target` is removable and resolve its (repo_root,
    /// path) for the shell-out. Pure — no state mutation.
    pub(in crate::workspace) fn validate_remove_lane(
        &self,
        target: LaneRef,
        cx: &gpui::App,
    ) -> Result<RemoveWorktreePlan, String> {
        let wt = self
            .lane_for(target)
            .ok_or_else(crate::surface::strings::modal::remove_lane_err_not_found)?;
        if !Self::lane_removable(wt) {
            return Err(crate::surface::strings::modal::remove_lane_err_cannot_remove());
        }
        // A run is only retired when it ends on its own, so removing the lane
        // would leave it working a checkout `git worktree remove` just
        // deleted, with no lane left to show or stop it from. Refusing matches
        // `git worktree remove`, which fails on the dirty checkout a running
        // flow makes.
        if RunsHost::flow_run(&wt.path, cx).is_some() {
            return Err(crate::surface::strings::modal::remove_lane_err_flow_running());
        }
        // The run host only knows this process. Another daruda — a debug build
        // beside a release one, which is why the lock root is deliberately
        // profile-independent — leaves no trace here but the lock. Git's own
        // dirty check is not the backstop: a run's artifacts sit under the
        // `.gitignore` the engine writes, so `worktree remove` cannot see
        // them, and the failure a modified file does cause is the one the
        // remove modal answers by offering `--force`.
        if let Some(holder) = self.lane_holder(&wt.path) {
            return Err(crate::surface::strings::modal::remove_lane_err_flow_elsewhere(holder.pid));
        }
        let repo_root = match &wt.kind {
            daruda_store::project::LaneKind::Git { repo_root, .. } => repo_root.clone(),
            _ => return Err(crate::surface::strings::modal::remove_lane_err_not_git()),
        };
        Ok(RemoveWorktreePlan {
            path: wt.path.clone(),
            repo_root,
            lock_dir: crate::workspace::flow::paths::lane_lock_dir(&self.lock_root, &wt.path),
        })
    }

    /// Post-git cleanup on the UI thread: switch away if active, then
    /// drop the entry and its runtime. Invariant: the active lane is
    /// always survivable because `validate_remove_lane` refuses
    /// main/default kinds, so at least one other entry remains.
    pub(in crate::workspace) fn finalize_remove_lane(
        &mut self,
        target: LaneRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Capture the path before removal so the per-lane `GlobalSkills` /
        // `McpState` Global entries can be pruned (else they grow
        // unbounded across the session).
        let removed_path = self.lane_for(target).map(|w| w.path.clone());

        // Fallback `LaneRef` to activate when removal strips the active
        // lane: prefer a sibling in the same project, else another
        // project's snap target so nothing wedges on a dangling ref.
        // `None` only in the degenerate about-to-be-empty case (the `[+]`
        // is hidden for non-git workspaces, so main lanes keep ≥1 each).
        let fallback_target: Option<LaneRef> = if self.active == target {
            let same_project = self.projects.get(target.project).and_then(|p| {
                p.lanes
                    .iter()
                    .find(|w| w.id != target.lane)
                    .map(|w| LaneRef {
                        project: target.project,
                        lane: w.id,
                    })
            });
            let cross_project = || {
                self.projects
                    .iter()
                    .find(|p| p.id != target.project)
                    .and_then(|p| p.snap_target())
            };
            same_project.or_else(cross_project)
        } else {
            None
        };
        if let Some(fallback) = fallback_target {
            self.activate_lane(fallback, window, cx);
        }
        // Release the removed lane's panes from PTY tracking before their
        // runtime drops — else the tracker keeps walking dead shell PIDs.
        // Gated on `target != self.active`: if no fallback was found
        // (degenerate about-to-be-empty case), dropping the active
        // runtime would break the "active runtime always present"
        // invariant. The window is closing then, so leave it.
        if target != self.active {
            self.forget_runtime_panes(|lane| *lane == target, window, cx);
            self.main_area.runtimes.remove(&target);
        }
        // Clear per-lane state too — else the notify watcher keeps
        // running, the cache holds stale paths, and the gitignore matcher
        // leaks. Dropping the entries also drops the embedded
        // `RecommendedWatcher`, stopping the kernel-side watch.
        self.lane_scoped.remove(&target);
        if let Some(project) = self.projects.get_mut(target.project) {
            project.lanes.retain(|w| w.id != target.lane);
        }
        self.page_details_follow_projects(window, cx);
        if let Some(path) = removed_path {
            use gpui::BorrowAppContext as _;
            cx.update_global::<crate::agent::skills::global::GlobalSkills, _>(|s, _| {
                s.forget_lane(&path);
            });
            cx.update_global::<crate::agent::mcp::McpState, _>(|s, _| {
                s.forget_lane(&path);
            });
        }
        // Skill scope follows the active lane's root; restart the watcher.
        self.refresh_skills_watcher(cx);
        self.refresh_mcp_watcher(window, cx);
        self.respawn_flow_watcher(cx);
        // Empty closure: see group_ops.rs:83. Only schedules persist.
        self.mutate_durable(cx, |_, _| {});
        // Force a render even when no fallback fired — the lane list
        // shrank and the dock would otherwise keep the removed row.
        cx.notify();
    }

    /// Resolve the active git repo_root from the active project's lane
    /// list. `None` when the workspace isn't git-backed. Lets callers
    /// (e.g. the `[+]` button) build a `CreateWorktreeModal` without
    /// traversing the lane list.
    pub(in crate::workspace) fn git_repo_root(&self) -> Option<std::path::PathBuf> {
        git_repo_root_of(self.active_lanes())
    }

    /// [`Self::git_repo_root`] for a named project rather than the active one.
    pub(in crate::workspace) fn git_repo_root_for_project(
        &self,
        project: ProjectId,
    ) -> Option<std::path::PathBuf> {
        git_repo_root_of(&self.project_for(project)?.lanes)
    }

    /// Post-git UI-thread work for a lane a person makes by hand: spawn a
    /// shell at the new checkout, wrap it in a Tab / LaneRuntime, register
    /// the Lane, and activate it. Errors leave the created worktree orphaned
    /// on disk with its branch checked out — `git worktree prune` keeps it,
    /// since its directory exists; `git worktree remove <path>` removes it —
    /// and bubble the message back to the modal.
    pub(in crate::workspace) fn finalize_terminal_lane(
        &mut self,
        plan: CreateWorktreePlan,
        project_id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PaneId, String> {
        if self.project_for(project_id).is_none() {
            return Err(crate::surface::strings::create_lane::err_no_active_project());
        }
        let account = self.default_account_selection_for_new_pane(None);
        let prepared = self.resolve_account(account, pane::AccountDomain::Any);
        let pane = self
            .create_pane_with_cwd(
                Some(plan.new_path.clone()),
                account,
                prepared.as_ref(),
                window,
                cx,
            )
            .map_err(|e| e.to_string())?;
        Ok(self.register_lane_with_pane(
            plan,
            project_id,
            pane,
            super::LaneReveal::Foreground,
            window,
            cx,
        ))
    }

    /// The same for an Agent chat rooted at the new checkout, as tasks and
    /// the control surface ask for, registered behind the lane the window
    /// shows when `reveal` is `Background`. A chat whose pinned agent is
    /// gone registers the lane with nothing open and opens no other agent
    /// in its place.
    pub(in crate::workspace) fn finalize_chat_lane(
        &mut self,
        plan: CreateWorktreePlan,
        project_id: ProjectId,
        chat: crate::workspace::ChatOpen,
        reveal: super::LaneReveal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PaneId, FinalizeError> {
        if self.project_for(project_id).is_none() {
            return Err(FinalizeError::ProjectClosed);
        }
        let Ok(agent_id) = self.resolve_chat_agent(&chat.agent) else {
            let lane = self.register_created_lane(plan, project_id, None, reveal, window, cx);
            return Err(FinalizeError::AgentUnavailable { lane });
        };
        // The pane parks Idle until it is connected below. No source pane
        // (new lane): a brand-new lane has neither a legacy `remote_cwd` nor
        // a `session_host` yet, so an agent whose command needs the legacy
        // `{{cwd}}` token parks in the "no remote path set" error rather
        // than connecting; every other launch shape resolves to `Local`.
        let pane = self.create_new_agent_chat_pane(
            agent_id,
            Some(plan.new_path.clone()),
            None,
            None,
            chat.mode,
            window,
            cx,
        );
        let pane_id = self.register_lane_with_pane(plan, project_id, pane, reveal, window, cx);
        // Focusing the pane is what connects an Agent chat's session; one
        // left behind connects here.
        if reveal == super::LaneReveal::Background {
            self.maybe_connect_agent_chat(pane_id, cx);
        }
        // Task starts deliver their prompt to this pane by id: a background
        // lane leaves `focused_pane_id` elsewhere.
        Ok(pane_id)
    }

    /// Wrap `pane` in the new lane's only tab and register the lane.
    fn register_lane_with_pane(
        &mut self,
        plan: CreateWorktreePlan,
        project_id: ProjectId,
        pane: pane::Pane,
        reveal: super::LaneReveal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        let pane_id = pane.id;
        let tab_id = self.alloc_tab_id();
        let tab = pane::TabEntry::single(tab_id, pane_id);
        let runtime = LaneRuntime::of_one_tab(tab, pane);
        self.register_created_lane(plan, project_id, Some(runtime), reveal, window, cx);
        pane_id
    }

    /// Register the worktree `git worktree add` just made as a lane of
    /// `project_id`, with `runtime` as what it has open — `None` for a lane
    /// that opens nothing, as a flow task's does: the run is what works there.
    pub(in crate::workspace) fn register_created_lane(
        &mut self,
        plan: CreateWorktreePlan,
        project_id: ProjectId,
        runtime: Option<LaneRuntime>,
        reveal: super::LaneReveal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LaneRef {
        let CreateWorktreePlan {
            branch,
            new_path,
            repo_root,
            base_ref,
            description,
            session_host,
        } = plan;
        let new_id = self.allocate_lane_id(project_id);
        let new_ref = LaneRef {
            project: project_id,
            lane: new_id,
        };
        let order = self
            .project_for(project_id)
            .map(|p| p.lanes.len())
            .unwrap_or(0) as u32;
        // A freshly-added linked lane's toplevel is exactly `new_path`
        // (where `git worktree add` writes the `.git` pointer). No
        // anchoring yet, so `path` and `worktree_root` start equal.
        let worktree_root = new_path.clone();
        let mut wt = crate::lane::Lane::git(
            new_id,
            new_path,
            Some(branch),
            repo_root,
            worktree_root,
            order,
        );
        wt.base_ref = base_ref;
        wt.description = description;
        if let Some(host) = session_host {
            wt.set_session_host(Some(host));
        }
        if let Some(project) = self.project_for_mut(project_id) {
            project.lanes.push(wt);
        }
        self.main_area
            .runtimes
            .insert(new_ref, runtime.unwrap_or_default());
        match reveal {
            super::LaneReveal::Foreground => self.activate_lane(new_ref, window, cx),
            super::LaneReveal::Background => {
                self.mutate_durable(cx, |_, _| {});
                cx.notify();
            }
        }
        self.page_details_follow_projects(window, cx);
        // New lane root → new project-skills directory to watch.
        self.refresh_skills_watcher(cx);
        self.refresh_mcp_watcher(window, cx);
        self.respawn_flow_watcher(cx);
        new_ref
    }

    /// Monotonic lane id allocator scoped to `project_id`. Walks both the
    /// lane list and every runtime key so a phantom key from a crash
    /// mid-remove never collides with a fresh id.
    fn allocate_lane_id(&self, project_id: ProjectId) -> LaneId {
        let max_list = self
            .project_for(project_id)
            .iter()
            .flat_map(|p| p.lanes.iter())
            .map(|w| w.id)
            .max();
        let max_map = self
            .main_area
            .runtimes
            .keys()
            .filter(|r| r.project == project_id)
            .map(|r| r.lane)
            .max();
        max_list
            .into_iter()
            .chain(max_map)
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
    }

    /// Open the Remove-lane confirmation modal for `target`. Single
    /// entry point shared by the left-dock row `×` button and the
    /// main-area inaccessible empty-state, so both spawn the identical
    /// validated modal instead of copying the build sequence. No-op
    /// when the lane is gone or non-removable (main / default kinds —
    /// those route through the project-delete flow instead).
    pub(in crate::workspace) fn open_remove_lane_modal(
        &mut self,
        target: LaneRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(wt) = self.lane_for(target) else {
            return;
        };
        if !Self::lane_removable(wt) {
            return;
        }
        let label = gpui::SharedString::from(wt.display_name());
        let path = gpui::SharedString::from(wt.path.to_string_lossy().into_owned());
        let plan = match self.validate_remove_lane(target, cx) {
            Ok(p) => p,
            Err(msg) => {
                let report = daruda_store::observability::error_report::ErrorReport::new(
                    crate::surface::strings::error::lane_remove_failed(),
                )
                .severity(daruda_store::observability::error_report::ErrorSeverity::Warning)
                .message(msg)
                .at(file!(), line!())
                .dedup("lane.open_remove_modal.validate")
                .build();
                self.report_error(report, cx);
                return;
            }
        };
        // Pull the branch name so the modal can offer "Also delete
        // branch X" — None for default / detached lanes (modal hides
        // the checkbox).
        let branch = self.lane_for(target).and_then(|w| match &w.kind {
            daruda_store::project::LaneKind::Git {
                branch: Some(b), ..
            } => Some(b.clone()),
            _ => None,
        });
        let ws_for_modal = cx.weak_entity();
        crate::workspace::dialog_helpers::open_form_modal(
            crate::surface::strings::modal::remove_lane_title(),
            None,
            move |window, cx| {
                crate::workspace::left_dock::projects::remove_modal::RemoveWorktreeModal::new(
                    ws_for_modal.clone(),
                    target,
                    label,
                    path,
                    plan,
                    window,
                    cx,
                )
                .with_branch(branch)
            },
            window,
            cx,
        );
    }

    /// Open the create-worktree form for `target`'s project from the
    /// project row's `[+]`. The project is activated first so
    /// `git_repo_root()` resolves the repository the form opens on.
    pub(in crate::workspace) fn open_create_lane_modal(
        &mut self,
        target: LaneRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_lane(target, window, cx);
        let Some(repo_root) = self.git_repo_root() else {
            return;
        };
        let project_id = target.project;
        let catalog = self.mirrors.session_hosts.clone();
        let workspace_for_modal = cx.weak_entity();
        crate::workspace::dialog_helpers::open_form_modal(
            crate::surface::strings::create_lane::button_title(),
            None,
            move |window, cx| {
                crate::workspace::left_dock::projects::create_modal::CreateWorktreeModal::new(
                    workspace_for_modal,
                    repo_root,
                    project_id,
                    catalog,
                    window,
                    cx,
                )
            },
            window,
            cx,
        );
    }

    /// Open "Merge into…" for `source` on `branch`. Targets are the other
    /// git worktrees with a branch in the *source's* project, not the
    /// active one (lane ids collide across projects). With no target the
    /// user gets an info toast instead of an empty modal.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::workspace) fn open_merge_lane_modal(
        &mut self,
        source: LaneRef,
        branch: String,
        base_ref: Option<String>,
        source_path: std::path::PathBuf,
        source_repo_root: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::workspace::left_dock::projects::merge_modal::{MergeModal, TargetOption};
        let target_options: Vec<TargetOption> = self
            .project_for(source.project)
            .map(|p| p.lanes.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter(|w| w.id != source.lane)
            .filter_map(|w| match &w.kind {
                daruda_store::project::LaneKind::Git {
                    branch: Some(b), ..
                } => Some(TargetOption {
                    wt_id: w.id,
                    branch: b.clone(),
                    wt_path: w.path.clone(),
                }),
                _ => None,
            })
            .collect();

        if target_options.is_empty() {
            let report = daruda_store::observability::error_report::ErrorReport::new(
                crate::surface::strings::modal::merge_no_targets(),
            )
            .severity(daruda_store::observability::error_report::ErrorSeverity::Info)
            .at(file!(), line!())
            .dedup("lane.merge.no_targets")
            .build();
            self.report_error(report, cx);
            return;
        }

        let workspace_weak = cx.weak_entity();
        crate::workspace::dialog_helpers::open_form_modal(
            crate::surface::strings::modal::merge_title(&branch),
            None,
            move |window, cx| {
                MergeModal::new(
                    source.project,
                    source.lane,
                    branch,
                    source_path,
                    source_repo_root,
                    target_options,
                    base_ref,
                    workspace_weak,
                    window,
                    cx,
                )
            },
            window,
            cx,
        );
    }

    /// Remove the currently active lane/project when its root directory
    /// is inaccessible (missing / access-denied). Routes by kind:
    /// removable git worktrees open the Remove-lane modal; a main or
    /// default lane stands in for the whole project, so it opens the
    /// delete-project chooser instead (there is no `git worktree
    /// remove` for the main checkout). No-op when the active lane is
    /// `Present` or absent — the affordance is only offered for the
    /// inaccessible empty-state.
    pub(in crate::workspace) fn request_remove_inaccessible_active(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.active_lane() else {
            return;
        };
        if active.availability == LaneAvailability::Present {
            return;
        }
        let target = self.active;
        if Self::lane_removable(active) {
            self.open_remove_lane_modal(target, window, cx);
        } else {
            self.open_delete_active_project_modal(window, cx);
        }
    }
}
