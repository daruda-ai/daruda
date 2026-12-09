//! Restore phase: the workspace-level state no project depends on.

use daruda_store::project::WorkspaceState;
use gpui::{Context, Window};

use crate::workspace::Workspace;

impl Workspace {
    /// Adopt the workspace-level state that does not depend on any project:
    /// docks, pages, the workspace UUID, groups and window geometry.
    pub(super) fn restore_workspace_chrome(
        &mut self,
        workspace: &WorkspaceState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let left_open = workspace.docks.left_open;
        let left_size = workspace.docks.left_size;
        self.docks.left.update(cx, |d, _| {
            d.is_open = left_open;
            if left_size.is_finite() && left_size > 0.0 {
                d.resize(left_size);
            }
        });
        self.pages
            .pull_requests
            .restore_layout(&workspace.pull_requests);
        self.sync_pr_search_placeholder(window, cx);
        self.docks.left_view = workspace.active_dock_view;
        self.docks.right_view = workspace.active_right_panel_view;
        self.restore_workspace_page(
            workspace
                .active_page
                .map(crate::workspace::pages::Page::from_stored),
            cx,
        );
        let bottom_open = workspace.docks.bottom_open;
        let bottom_size = workspace.docks.bottom_size;
        self.docks.bottom.update(cx, |d, _| {
            d.is_open = bottom_open;
            if bottom_size > 0.0 {
                d.size = bottom_size;
            }
        });
        let right_open = workspace.docks.right_open;
        let right_size = workspace.docks.right_size;
        self.docks.right.update(cx, |d, _| {
            d.is_open = right_open;
            if right_size > 0.0 {
                d.size = right_size;
            }
        });

        // Adopt the persisted workspace UUID so subsequent saves land
        // on the same on-disk record.
        self.uuid = workspace.uuid;

        // Restore workspace-level multi-project metadata.
        self.window_open_policy = workspace.window_open_policy;
        self.groups = crate::workspace::group_ops::Groups::restored(
            workspace.groups.clone(),
            workspace.next_group_id,
        );
        // Cache window bounds so the next save round-trips the same
        // geometry even if `observe_window_bounds` hasn't fired yet.
        self.window_runtime.cached_bounds = Some(workspace.window.clone());
    }
}
