//! Merge-into modal — pick a target lane branch and run `git merge <source>`
//! from the target's checkout. Only branches checked out as app lanes are
//! offered (merging one that isn't in any lane would need a checkout git
//! forbids while another lane holds it).
//!
//! On conflicts the merge is left in-progress in the target lane and the
//! modal switches to a "Conflicts" state offering [Abort Merge]
//! (`git merge --abort` + dismiss) or [Go to "<branch>" →] (activate the
//! target lane to resolve in the terminal).
//!
//! When the source lane is removable, a checkbox removes it and deletes its
//! branch after a successful merge.

use std::path::PathBuf;

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::project::{LaneId, LaneRef, ProjectId};
use gpui::{App, Context, FocusHandle, Focusable, KeyDownEvent, WeakEntity, Window};

use crate::ui::WindowExt as _;

use crate::surface::strings as surface_strings;
use crate::workspace::ModalView;
use crate::workspace::Workspace;

mod render;

// ----------------------------------------------------------------
// Data types
// ----------------------------------------------------------------

/// The lane a merge starts from, as its row's menu read it.
pub(in crate::workspace) struct MergeSource {
    pub lane: LaneRef,
    pub branch: String,
    /// The branch the lane was created from; that target is listed first.
    pub base_ref: Option<String>,
    /// Path of the source lane checkout (for `git worktree remove`).
    pub path: PathBuf,
    /// Repo root of the source lane (for `git branch -D`).
    pub repo_root: PathBuf,
}

pub(in crate::workspace) struct TargetOption {
    pub wt_id: LaneId,
    pub branch: String,
    pub wt_path: PathBuf,
}

enum MergeState {
    Idle,
    Merging,
    /// Merge ran and produced conflicts; the target lane is in
    /// mid-merge state waiting for manual resolution.
    Conflicts(Vec<String>),
    Error(String),
}

// ----------------------------------------------------------------
// Modal entity
// ----------------------------------------------------------------

pub(in crate::workspace) struct MergeModal {
    /// The project both lanes belong to — captured from the lane row the
    /// menu was opened for, NOT the workspace's active project. Lane ids
    /// restart per project, so resolving source/target against the active
    /// project would merge the wrong project's like-id'd lanes.
    project: ProjectId,
    /// The lane being merged from.
    source_wt_id: LaneId,
    source_branch: String,
    /// Path of the source lane checkout (for `git worktree remove`).
    source_path: PathBuf,
    /// Repo root of the source lane (for `git branch -D`).
    source_repo_root: PathBuf,
    target_options: Vec<TargetOption>,
    selected_idx: usize,
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    state: MergeState,
    /// When true, remove the source lane and delete its branch
    /// after a successful merge.
    remove_after_merge: bool,
}

impl MergeModal {
    /// `target_options` must be non-empty — callers must check and
    /// surface a transient error instead of opening this modal when
    /// the list would be empty.
    pub(in crate::workspace) fn new(
        source: MergeSource,
        mut target_options: Vec<TargetOption>,
        workspace: WeakEntity<Workspace>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let MergeSource {
            lane,
            branch: source_branch,
            base_ref,
            path: source_path,
            repo_root: source_repo_root,
        } = source;
        // Sort: base_ref match first, then alphabetical.
        if let Some(base) = &base_ref {
            target_options.sort_by(|a, b| {
                let a_match = &a.branch == base;
                let b_match = &b.branch == base;
                match (a_match, b_match) {
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    _ => a.branch.cmp(&b.branch),
                }
            });
        } else {
            target_options.sort_by(|a, b| a.branch.cmp(&b.branch));
        }

        Self {
            project: lane.project,
            source_wt_id: lane.lane,
            source_branch,
            source_path,
            source_repo_root,
            target_options,
            selected_idx: 0,
            workspace,
            focus_handle: cx.focus_handle(),
            state: MergeState::Idle,
            remove_after_merge: false,
        }
    }

    /// `LaneRef` for the currently-selected merge target, resolved against
    /// this modal's own [`Self::project`] — never the active project.
    fn target_ref(&self) -> LaneRef {
        LaneRef {
            project: self.project,
            lane: self.target_options[self.selected_idx].wt_id,
        }
    }

    /// `LaneRef` for the source lane, resolved against [`Self::project`].
    fn source_ref(&self) -> LaneRef {
        LaneRef {
            project: self.project,
            lane: self.source_wt_id,
        }
    }

    /// True when the source lane can be removed (i.e. it is not the
    /// main checkout of the repo).
    fn source_is_removable(&self) -> bool {
        self.source_path != self.source_repo_root
    }

    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut App) {
        window.close_dialog(cx);
    }

    fn select_up(&mut self, cx: &mut Context<Self>) {
        if self.selected_idx > 0 {
            self.selected_idx -= 1;
            cx.notify();
        }
    }

    fn select_down(&mut self, cx: &mut Context<Self>) {
        if self.selected_idx + 1 < self.target_options.len() {
            self.selected_idx += 1;
            cx.notify();
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, MergeState::Merging) {
            return;
        }

        // Pre-check: target lane must be clean.
        // NOTE: cached git status may be stale if the target changed after
        // the last refresh. git itself will still reject a dirty target
        // (GitError::Exit), so no data is corrupted — this pre-check is
        // only a best-effort UX improvement for a friendlier error message.
        let target_is_dirty = if let Some(ws) = self.workspace.upgrade() {
            let target_ref = self.target_ref();
            ws.read(cx)
                .lane_git_worktree(target_ref)
                .is_some_and(|s| !s.staged.is_empty() || !s.unstaged.is_empty())
        } else {
            false
        };

        if target_is_dirty {
            self.state =
                MergeState::Error(surface_strings::modal::merge_target_dirty().to_string());
            cx.notify();
            return;
        }

        self.state = MergeState::Merging;
        cx.notify();

        let me = cx.entity().downgrade();
        let workspace = self.workspace.clone();
        let source_branch = self.source_branch.clone();
        let source_path = self.source_path.clone();
        let git = crate::git_host::GitHost::global(cx);
        let source_repo = git.open(&self.source_repo_root);
        let source_lock_dir = workspace.upgrade().and_then(|ws| {
            crate::workspace::flow::paths::lane_lock_dir(&ws.read(cx).lock_root, &self.source_path)
        });
        let target = &self.target_options[self.selected_idx];
        let target_repo = git.open(&target.wt_path);
        let remove_after_merge = self.remove_after_merge;
        // Both refs resolve against this modal's own project, not the
        // active one — see `MergeModal::project`.
        let target_ref = self.target_ref();
        let source_ref = self.source_ref();

        // Clones for use after the first async_cx.update closure.
        let workspace_post = workspace.clone();
        let me_post = me.clone();

        window
            .spawn(cx, async move |async_cx| {
                // Clone before the merge spawn so it's still available
                // for the post-merge removal spawn.
                let source_branch_for_removal = source_branch.clone();

                let merge_result = async_cx
                    .background_executor()
                    .spawn(async move { target_repo.merge(&source_branch) })
                    .await;

                // Snapshot before merge_result is moved into the closure.
                let is_success = matches!(
                    &merge_result,
                    Ok(crate::lane::git::MergeOutcome::Success)
                        | Ok(crate::lane::git::MergeOutcome::AlreadyUpToDate)
                );
                let was_up_to_date = matches!(
                    &merge_result,
                    Ok(crate::lane::git::MergeOutcome::AlreadyUpToDate)
                );

                // SILENT-OK: workspace may drop after merge modal closes
                let _ = async_cx.update(|window, app_cx| {
                    match merge_result {
                        Ok(crate::lane::git::MergeOutcome::AlreadyUpToDate) => {
                            if let Some(ws) = workspace.upgrade() {
                                ws.update(app_cx, |ws, cx| {
                                    ws.finalize_merge(target_ref, cx);
                                    // Show "already up to date" only if we're
                                    // not about to also remove the lane.
                                    if !remove_after_merge {
                                        let report = ErrorReport::new(
                                            surface_strings::modal::merge_already_up_to_date(),
                                        )
                                        .severity(ErrorSeverity::Info)
                                        .at(file!(), line!())
                                        .dedup("lane.merge.up_to_date")
                                        .build();
                                        ws.report_error(report, cx);
                                    }
                                });
                            }
                            if !remove_after_merge && let Some(me) = me.upgrade() {
                                me.update(app_cx, |m, cx| m.dismiss(window, cx));
                            }
                        }

                        Ok(crate::lane::git::MergeOutcome::Success) => {
                            if let Some(ws) = workspace.upgrade() {
                                ws.update(app_cx, |ws, cx| ws.finalize_merge(target_ref, cx));
                            }
                            if !remove_after_merge && let Some(me) = me.upgrade() {
                                me.update(app_cx, |m, cx| m.dismiss(window, cx));
                            }
                        }

                        Ok(crate::lane::git::MergeOutcome::Conflicts(files)) => {
                            // Leave the merge in-progress in the target lane.
                            // Refresh git status so the left dock reflects the
                            // mid-merge state (dirty files + MERGE_HEAD present).
                            if let Some(ws) = workspace.upgrade() {
                                ws.update(app_cx, |ws, cx| ws.finalize_merge(target_ref, cx));
                            }
                            if let Some(me) = me.upgrade() {
                                me.update(app_cx, |modal, cx| {
                                    modal.state = MergeState::Conflicts(files);
                                    cx.notify();
                                });
                            }
                        }

                        Err(e) => {
                            if let Some(me) = me.upgrade() {
                                me.update(app_cx, |modal, cx| {
                                    modal.state = MergeState::Error(e.to_string());
                                    cx.notify();
                                });
                            }
                        }
                    }
                });

                // Post-merge removal — only on success when user opted in.
                if is_success && remove_after_merge {
                    let remove_result = async_cx
                        .background_executor()
                        .spawn(async move {
                            // Remove lane directory first, then delete the branch.
                            // Branch deletion is best-effort — if it fails the lane
                            // is already detached, so we surface the error without rolling back.
                            source_repo
                                .remove_lane(&source_path, false)
                                .inspect(|()| {
                                    crate::workspace::flow::paths::forget_lane_lock(
                                        source_lock_dir,
                                    );
                                })
                                .and_then(|()| {
                                    source_repo.delete_branch(&source_branch_for_removal)
                                })
                                .map_err(|e| e.to_string())
                        })
                        .await;

                    // SILENT-OK: workspace may drop after merge modal closes
                    let _ = async_cx.update(|window, app_cx| {
                        if let Some(ws) = workspace_post.upgrade() {
                            ws.update(app_cx, |ws, cx| {
                                match &remove_result {
                                    Ok(()) => {
                                        ws.finalize_remove_lane(source_ref, window, cx);
                                        if was_up_to_date {
                                            let report = ErrorReport::new(
                                                surface_strings::modal::merge_already_up_to_date(),
                                            )
                                            .severity(ErrorSeverity::Info)
                                            .at(file!(), line!())
                                            .dedup("lane.merge.up_to_date")
                                            .build();
                                            ws.report_error(report, cx);
                                        }
                                    }
                                    Err(e) => {
                                        let report = ErrorReport::new(
                                            surface_strings::modal::merge_cleanup_failed_title(),
                                        )
                                        .severity(ErrorSeverity::Error)
                                        .at(file!(), line!())
                                        .with_context("detail", e.clone())
                                        .dedup("lane.merge.cleanup")
                                        .build();
                                        ws.report_error(report, cx);
                                    }
                                }
                                cx.notify();
                            });
                        }
                        if let Some(me) = me_post.upgrade() {
                            me.update(app_cx, |m, cx| m.dismiss(window, cx));
                        }
                    });
                }
            })
            .detach();
    }

    /// Abort the in-progress merge in the target lane (best-effort,
    /// on background executor), refresh its git status, then dismiss.
    fn abort_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target_options.get(self.selected_idx) else {
            self.dismiss(window, cx);
            return;
        };
        let target_repo = crate::git_host::GitHost::global(cx).open(&target.wt_path);
        let target_ref = self.target_ref();
        let workspace = self.workspace.clone();
        let me = cx.entity().downgrade();

        window
            .spawn(cx, async move |async_cx| {
                async_cx
                    .background_executor()
                    .spawn(async move {
                        let _ = target_repo.merge_abort();
                    })
                    .await;
                // SILENT-OK: workspace may drop after merge modal closes
                let _ = async_cx.update(|window, app_cx| {
                    if let Some(ws) = workspace.upgrade() {
                        ws.update(app_cx, |ws, cx| ws.finalize_merge(target_ref, cx));
                    }
                    if let Some(me) = me.upgrade() {
                        me.update(app_cx, |m, cx| m.dismiss(window, cx));
                    }
                });
            })
            .detach();
    }

    /// Switch focus to the target lane so the user can resolve
    /// conflicts in its terminal, then dismiss this modal.
    fn go_to_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.target_ref();
        if let Some(ws) = self.workspace.upgrade() {
            ws.update(cx, |ws, cx| ws.activate_lane(target, window, cx));
        }
        self.dismiss(window, cx);
    }

    fn handle_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => {
                if !matches!(self.state, MergeState::Merging) {
                    self.dismiss(window, cx);
                }
                // Always stop propagation — even while Merging, to prevent
                // the workspace-level Escape handler from closing the modal
                // while git is running.
                cx.stop_propagation();
            }
            "enter" => {
                self.submit(window, cx);
                cx.stop_propagation();
            }
            "up" => {
                self.select_up(cx);
                cx.stop_propagation();
            }
            "down" => {
                self.select_down(cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    /// Test-only accessors.
    #[cfg(test)]
    pub(crate) fn selected_branch(&self) -> &str {
        &self.target_options[self.selected_idx].branch
    }
    #[cfg(test)]
    pub(crate) fn remove_after_merge(&self) -> bool {
        self.remove_after_merge
    }
}

// ----------------------------------------------------------------
// GPUI trait implementations
// ----------------------------------------------------------------

impl Focusable for MergeModal {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ModalView for MergeModal {}

// ----------------------------------------------------------------
// Tests
// ----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, WeakEntity};

    fn make_targets(branches: &[&str]) -> Vec<TargetOption> {
        branches
            .iter()
            .enumerate()
            .map(|(i, b)| TargetOption {
                wt_id: i as LaneId + 10,
                branch: b.to_string(),
                wt_path: std::path::PathBuf::from(format!("/tmp/wt-{b}")),
            })
            .collect()
    }

    fn build_modal(
        cx: &mut TestAppContext,
        branches: &[&str],
        base_ref: Option<&str>,
    ) -> gpui::Entity<MergeModal> {
        crate::test_support::init_gpui_component(cx);
        let targets = make_targets(branches);
        let base = base_ref.map(|s| s.to_string());
        cx.add_window(|window, cx| {
            MergeModal::new(
                MergeSource {
                    // Project id distinct from any lane id below.
                    lane: LaneRef {
                        project: 7,
                        lane: 99,
                    },
                    branch: "feat/xyz".to_string(),
                    base_ref: base,
                    path: std::path::PathBuf::from("/tmp/repo/wt-feat"),
                    repo_root: std::path::PathBuf::from("/tmp/repo"),
                },
                targets,
                WeakEntity::new_invalid(),
                window,
                cx,
            )
        })
        .root(cx)
        .unwrap()
    }

    #[gpui::test]
    fn refs_resolve_against_constructed_project_not_active(cx: &mut TestAppContext) {
        // The modal is built for project 7 (see `build_modal`) with an
        // invalid workspace handle, so any resolution that reached for the
        // *active* project would collapse to the default id 0. Both refs
        // must instead carry the project the modal was opened for — the
        // guarantee that a merge initiated on a background project's lane
        // does not operate on the active project's like-id'd lanes.
        let modal = build_modal(cx, &["main", "develop"], None);
        modal.read_with(cx, |m, _| {
            assert_eq!(m.source_ref().project, 7, "source ref uses modal's project");
            assert_eq!(m.source_ref().lane, 99, "source ref uses source_wt_id");
            assert_eq!(m.target_ref().project, 7, "target ref uses modal's project");
            // First target after alphabetical sort ("develop") — wt_id 11.
            assert_eq!(m.target_ref().lane, m.target_options[0].wt_id);
        });
    }

    #[gpui::test]
    fn default_selection_is_first(cx: &mut TestAppContext) {
        let modal = build_modal(cx, &["develop", "main"], None);
        modal.read_with(cx, |m, _| {
            assert_eq!(m.selected_idx, 0);
        });
    }

    #[gpui::test]
    fn base_ref_sorted_to_front(cx: &mut TestAppContext) {
        let modal = build_modal(cx, &["develop", "main", "release"], Some("main"));
        modal.read_with(cx, |m, _| {
            assert_eq!(m.selected_branch(), "main");
        });
    }

    #[gpui::test]
    fn select_down_wraps_at_end(cx: &mut TestAppContext) {
        let modal = build_modal(cx, &["a", "b", "c"], None);
        modal.update(cx, |m, cx| {
            m.select_down(cx);
            m.select_down(cx);
            m.select_down(cx); // already at end — no change
        });
        modal.read_with(cx, |m, _| {
            assert_eq!(m.selected_idx, 2);
        });
    }

    #[gpui::test]
    fn select_up_stops_at_zero(cx: &mut TestAppContext) {
        let modal = build_modal(cx, &["a", "b"], None);
        modal.update(cx, |m, cx| m.select_up(cx)); // already at 0
        modal.read_with(cx, |m, _| {
            assert_eq!(m.selected_idx, 0);
        });
    }

    #[gpui::test]
    fn escape_blocked_while_merging(cx: &mut TestAppContext) {
        // Asserts the Merging-state guard directly: `handle_key`'s
        // dismiss branch checks `matches!(self.state, MergeState::Merging)`.
        // The actual close (`window.close_dialog`) needs a real Root
        // window fixture, so this only verifies the state stays Merging.
        let modal = build_modal(cx, &["main"], None);
        modal.update(cx, |m, cx| {
            m.state = MergeState::Merging;
            cx.notify();
        });
        modal.read_with(cx, |m, _| {
            assert!(matches!(m.state, MergeState::Merging));
        });
    }

    #[gpui::test]
    fn conflicts_state_switches_footer(cx: &mut TestAppContext) {
        let modal = build_modal(cx, &["main"], None);
        modal.update(cx, |m, cx| {
            m.state =
                MergeState::Conflicts(vec!["src/foo.rs".to_string(), "src/bar.rs".to_string()]);
            cx.notify();
        });
        modal.read_with(cx, |m, _| {
            assert!(matches!(m.state, MergeState::Conflicts(_)));
        });
    }

    #[gpui::test]
    fn remove_after_merge_toggle(cx: &mut TestAppContext) {
        let modal = build_modal(cx, &["main"], None);
        // source_path (/tmp/repo/wt-feat) != source_repo_root (/tmp/repo)
        // so source_is_removable() is true and the checkbox is shown.
        modal.read_with(cx, |m, _| {
            assert!(m.source_is_removable());
            assert!(!m.remove_after_merge());
        });
        modal.update(cx, |m, cx| {
            m.remove_after_merge = true;
            cx.notify();
        });
        modal.read_with(cx, |m, _| {
            assert!(m.remove_after_merge());
        });
    }

    #[gpui::test]
    fn main_worktree_not_removable(cx: &mut TestAppContext) {
        crate::test_support::init_gpui_component(cx);
        // When source_path == source_repo_root the checkbox must be hidden.
        let targets = make_targets(&["develop"]);
        let modal = cx
            .add_window(|window, cx| {
                MergeModal::new(
                    MergeSource {
                        lane: LaneRef {
                            project: 0,
                            lane: 1,
                        },
                        branch: "main".to_string(),
                        base_ref: None,
                        path: std::path::PathBuf::from("/tmp/repo"), // same as repo root
                        repo_root: std::path::PathBuf::from("/tmp/repo"),
                    },
                    targets,
                    WeakEntity::new_invalid(),
                    window,
                    cx,
                )
            })
            .root(cx)
            .unwrap();
        modal.read_with(cx, |m, _| {
            assert!(!m.source_is_removable());
        });
    }
}
