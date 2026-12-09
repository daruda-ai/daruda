//! Restore phase: rebuild every lane's runtime (tabs, side tabs, focus and
//! terminal output) and hand the active pane the keyboard.

use std::collections::{BTreeMap, HashMap};

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::system_info::redact_home;
use daruda_store::project::{ProjectState, SerializedLane, WorkspaceState};
use gpui::{Context, Window};

use crate::lane::availability::LaneAvailability;
use crate::workspace::LaneRuntime;
use crate::workspace::Workspace;
use crate::workspace::main_area::pane::{self, TabEntry};
use crate::workspace::main_area::pane_tree::{self as pane_tree};
use crate::workspace::main_area::side_group::SideGroup;
use crate::workspace::main_area::tab_strip::TabStrip;

impl Workspace {
    /// Rebuild and install every lane's runtime. Returns the active lane's
    /// focused pane when the active lane was rebuilt.
    pub(super) fn restore_lane_runtimes(
        &mut self,
        workspace: &WorkspaceState,
        project_states: &[ProjectState],
        terminal_snapshots: &BTreeMap<u64, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<pane_tree::PaneId> {
        let mut active_focus: Option<pane_tree::PaneId> = None;
        for (idx, ps) in project_states.iter().enumerate() {
            let runtime_project_id = idx as daruda_store::project::ProjectId;
            for swt in &ps.lanes {
                let wt_ref = daruda_store::project::LaneRef {
                    project: runtime_project_id,
                    lane: swt.id,
                };
                let Some(runtime) = self.restore_lane_runtime(
                    wt_ref,
                    swt,
                    workspace.focused_pane_id,
                    terminal_snapshots,
                    window,
                    cx,
                ) else {
                    continue;
                };
                if wt_ref == self.active {
                    active_focus = Some(runtime.focused_pane_id);
                }
                self.main_area.runtimes.insert(wt_ref, runtime);
            }
        }
        active_focus
    }

    /// Rebuild one lane's runtime from its saved tabs and side tabs, or
    /// `None` when the lane's root is unavailable.
    fn restore_lane_runtime(
        &mut self,
        wt_ref: daruda_store::project::LaneRef,
        swt: &SerializedLane,
        saved_focus: daruda_store::project::PaneId,
        terminal_snapshots: &BTreeMap<u64, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<LaneRuntime> {
        // A non-`Present` lane cannot host a usable PTY/file-tree,
        // so skip its pane/tab rebuild — including the active lane,
        // so a missing active root never spawns a shell into a dead
        // cwd. The Warning toast still fires (carries the lost path).
        let unavailable = self
            .lane_for(wt_ref)
            .map(|l| l.availability != LaneAvailability::Present)
            .unwrap_or(false);
        if unavailable {
            let report = ErrorReport::new(crate::surface::strings::error::lane_path_not_found())
                .severity(ErrorSeverity::Warning)
                .at(file!(), line!())
                .with_context("path", redact_home(&swt.path))
                .dedup("lane.restore.missing_path")
                .build();
            self.report_error(report, cx);
            return None;
        }

        // Build this lane's panes into a local scratch buffer so
        // the recursion never touches `self`'s runtimes — the
        // finished `Vec` becomes `LaneRuntime.panes` in one
        // `insert`, uniform for active and parked alike.
        let mut scratch: Vec<pane::Pane> = Vec::new();
        let mut id_map: HashMap<u64, pane_tree::PaneId> = HashMap::new();
        let (tabs, wt_active_tab) =
            self.rebuild_lane_tabs(swt, &mut id_map, &mut scratch, window, cx);

        let side = match &swt.side {
            Some(saved) => {
                self.rebuild_side_group(saved, &swt.path, &mut id_map, &mut scratch, window, cx)
            }
            None => SideGroup::default(),
        };

        let focused = self.restored_lane_focus(wt_ref, &tabs, wt_active_tab, &id_map, saved_focus);

        self.restore_lane_terminal_output(
            wt_ref.project,
            &id_map,
            &scratch,
            terminal_snapshots,
            cx,
        );
        Some(LaneRuntime::restored(
            TabStrip::restored(tabs, wt_active_tab),
            scratch,
            focused,
            side,
        ))
    }

    /// Rebuild a lane's saved tabs into `scratch`, mapping each saved pane id
    /// in `id_map`. Returns the tabs that came back and the index of the one
    /// to show.
    fn rebuild_lane_tabs(
        &mut self,
        swt: &SerializedLane,
        id_map: &mut HashMap<u64, pane_tree::PaneId>,
        scratch: &mut Vec<pane::Pane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<TabEntry>, usize) {
        let mut tabs: Vec<TabEntry> = Vec::new();
        // The saved active index counts the saved tabs; the ones that
        // did not come back must not shift it onto a neighbour.
        let mut kept_before_active = 0;

        for (ix, stab) in swt.tabs.iter().enumerate() {
            // A tab that fails part-way leaves the panes it did
            // build in `scratch`; they go with it.
            let built_before = scratch.len();
            match self.rebuild_layout(&stab.layout, Some(&swt.path), id_map, scratch, window, cx) {
                // Every leaf of it dropped out: nothing to restore.
                Ok(None) => {}
                Ok(Some(layout)) => {
                    let last_focus = id_map
                        .get(&stab.last_focused_pane)
                        .copied()
                        .unwrap_or_else(|| layout.first_leaf());
                    let tab_id = self.alloc_tab_id();
                    if ix < swt.active_tab_index {
                        kept_before_active += 1;
                    }
                    tabs.push(TabEntry {
                        id: tab_id,
                        layout,
                        last_focused_pane: last_focus,
                        user_label: stab
                            .user_label
                            .as_ref()
                            .map(|s| gpui::SharedString::from(s.clone())),
                    });
                }
                Err(e) => {
                    // Only this tab is lost; the lane's other tabs
                    // and every lane after it still restore.
                    self.report_pane_error(
                        &crate::surface::strings::error::pane_context_restore(),
                        e,
                        cx,
                    );
                    scratch.truncate(built_before);
                }
            }
        }

        let wt_active_tab = kept_before_active.min(tabs.len().saturating_sub(1));
        (tabs, wt_active_tab)
    }

    /// The pane a restored lane focuses: for the active lane, the saved
    /// focused pane when it is a leaf of the shown tab; otherwise the shown
    /// tab's last focused pane.
    fn restored_lane_focus(
        &self,
        wt_ref: daruda_store::project::LaneRef,
        tabs: &[TabEntry],
        wt_active_tab: usize,
        id_map: &HashMap<u64, pane_tree::PaneId>,
        saved_focus: daruda_store::project::PaneId,
    ) -> pane_tree::PaneId {
        if wt_ref == self.active {
            let focused_tab = tabs.get(wt_active_tab);
            let leaves = focused_tab.map(|t| t.layout.pane_ids());
            id_map
                .get(&saved_focus)
                .copied()
                .filter(|id| leaves.as_ref().is_some_and(|l| l.contains(id)))
                .unwrap_or_else(|| {
                    focused_tab.map_or(pane_tree::PaneId::NONE, |t| t.last_focused_pane)
                })
        } else {
            tabs.get(wt_active_tab)
                .map(|t| t.last_focused_pane)
                .unwrap_or_default()
        }
    }

    /// Replay each rebuilt terminal's saved output, when the project
    /// restores terminal output.
    fn restore_lane_terminal_output(
        &self,
        project_id: daruda_store::project::ProjectId,
        id_map: &HashMap<u64, pane_tree::PaneId>,
        scratch: &[pane::Pane],
        terminal_snapshots: &BTreeMap<u64, String>,
        cx: &mut Context<Self>,
    ) {
        let restore_output = self.restore_terminal_output_for(project_id, cx);
        for (old_id, new_id) in id_map {
            if !restore_output {
                break;
            }
            if let Some(text) = terminal_snapshots.get(old_id)
                && let Some(view) = scratch
                    .iter()
                    .find(|pane| pane.id == *new_id)
                    .and_then(|pane| pane.terminal_view())
            {
                view.update(cx, |view, cx| {
                    view.restore_text_snapshot(
                        text,
                        &crate::surface::strings::terminal::restored_output(),
                        cx,
                    )
                });
            }
        }
    }

    /// Give the restored active pane the keyboard (or the workspace, when a
    /// page is shown) and the bottom input.
    pub(super) fn focus_restored_pane(
        &mut self,
        focus: pane_tree::PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bump_activity(focus);
        if self.active_page().is_none() {
            self.focus_pane(focus, window, cx);
        } else {
            self.window_runtime.focus_handle.focus(window, cx);
        }
        // Seed the input-draft owner so text typed into the bottom
        // input before the first focus change is attributed to the
        // restored pane. `set_focused_pane` is avoided here: it would
        // notify a not-yet-cached view (see its doc), and
        // `focused_pane_id` is already restored from the runtime.
        if self.pane_consumes_bottom_input(focus) {
            self.input_dock.set_owner(Some(focus));
        }
    }
}
