//! The frame body: left dock, the main area (tab groups over the bottom
//! dock), right dock, and the docks' resize handles.

use gpui::{Context, Window, div, prelude::*, px};

use crate::workspace::Workspace;
use crate::workspace::layout::DockPosition;
use crate::workspace::main_area::pane_drag_ops::PaneHeaderDrag;
use crate::workspace::main_area::side_group::GroupsShown;
use crate::workspace::main_area::tab_drag_ops::TabDrag;
use crate::workspace::render::center;
use crate::workspace::render::docks::{DockFrame, dock_resize_handle};

impl Workspace {
    /// BodyLayout: [LeftDock] [MainArea] [RightDock]
    /// Resize handles are absolutely positioned overlays centered on each
    /// dock's border (see `dock_resize_handle`) — they don't consume flex
    /// space, so toggling docks doesn't reflow layout.
    pub(super) fn frame_body(
        &self,
        docks: &DockFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let main_area = self.frame_main_area(docks, window, cx);
        div()
            .flex_1()
            .flex()
            .flex_row()
            .relative()
            .overflow_hidden()
            // `.cached()`: the left dock re-renders only when its staged
            // snapshot content changes. The staging path diffs each frame's
            // `LeftDockSnapshot` (`content_differs`) and dirties the dock
            // only on a real change, so any workspace `cx.notify()` (source
            // mutations, lane/project/group CRUD, git ops, file-tree ops,
            // claude status) refreshes it for free. On unrelated parent
            // repaints (terminal output) the cached layout + paint is recycled
            // instead of rebuilding the entire Worktrees / Git-changes / Files
            // tree. The status pulse still dirties the dock directly to
            // advance badge animation (its frames aren't in the snapshot).
            // Embedded `git_commit_input` and focus/scroll handles self-notify
            // and dirty the dock as an ancestor (Pitfall #10).
            .child(
                gpui::AnyView::from(self.docks.left.clone()).cached(
                    gpui::StyleRefinement::default()
                        .h_full()
                        .w(gpui::px(docks.left_dock_size)),
                ),
            )
            .child(main_area)
            // `.cached()`: staging diffs `RightDockSnapshot`
            // (`content_differs`) and repaints only on real change, so a
            // workspace `cx.notify()` suffices. Exceptions keeping an
            // explicit `notify_right_dock`: the status pulse and task-live
            // tick, whose changes (animation, `now`) aren't in the snapshot.
            .when(docks.right_dock_open, |el| {
                el.child(
                    gpui::AnyView::from(self.docks.right.clone()).cached(
                        gpui::StyleRefinement::default()
                            .h_full()
                            .w(gpui::px(docks.right_dock_size)),
                    ),
                )
            })
            .child(dock_resize_handle(
                DockPosition::Left,
                docks.left_dock_size,
                docks.dragged_dock,
                cx,
            ))
            .when(docks.right_dock_open, |el| {
                el.child(dock_resize_handle(
                    DockPosition::Right,
                    docks.right_dock_size,
                    docks.dragged_dock,
                    cx,
                ))
            })
    }

    /// The tab groups over the bottom dock and its resize handle.
    fn frame_main_area(
        &self,
        docks: &DockFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let groups = self.frame_groups(window, cx);
        let bottom_shown = docks.bottom_dock_open && self.active_page().is_none();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .child(groups)
            // `.cached()`: when the bottom dock isn't notified (its
            // snapshot was staged unchanged), GPUI recycles its previous
            // layout + paint instead of re-rendering the macro grid /
            // terminal input on every parent repaint. The self-notifying
            // terminal input entity inside still repaints on its own edits
            // (Pitfall #10).
            .when(bottom_shown, |el| {
                el.child(
                    gpui::AnyView::from(self.docks.bottom.clone()).cached(
                        gpui::StyleRefinement::default()
                            .w_full()
                            .h(gpui::px(docks.bottom_dock_size)),
                    ),
                )
            })
            .when(bottom_shown, |el| {
                el.child(dock_resize_handle(
                    DockPosition::Bottom,
                    docks.bottom_dock_size,
                    docks.dragged_dock,
                    cx,
                ))
            })
    }

    /// The worktree's tabs, and beside them its side tabs when shown.
    fn frame_groups(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let tab_bar = self.build_tab_bar(cx);
        // Content area — the active tab's pane layout, the inaccessible-
        // lane empty state, or a blank fallback (`center.rs`).
        let center_content = center::render_center_content(self, window, cx);
        let pane_area = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .on_drag_move::<PaneHeaderDrag>(cx.listener(Self::update_pane_drag_from_move))
            .on_drag_move::<TabDrag>(cx.listener(Self::update_tab_merge_hover_from_move))
            .child(center_content);
        let tabs_column = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(self.active_page().is_none(), |el| el.child(tab_bar))
            .child(pane_area);
        let groups = div().flex_1().min_h_0().w_full().flex().flex_row();
        match self.groups_shown() {
            GroupsShown::Tabs => groups.child(tabs_column),
            GroupsShown::Side => groups.child(self.build_side_group(cx)),
            GroupsShown::Both { side, .. } => groups
                .child(tabs_column)
                .child(self.build_side_divider(cx))
                .child(
                    div()
                        .flex_none()
                        .w(px(side))
                        .h_full()
                        .child(self.build_side_group(cx)),
                ),
        }
    }
}
