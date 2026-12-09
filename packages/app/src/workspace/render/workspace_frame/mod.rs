//! The workspace frame: title bar, tab strip, panes and docks, plus the
//! root's key context and action listeners.

use crate::ui::theme;
use gpui::{Context, KeyContext, Window, div, prelude::*, px};

use super::docks::{DockFrame, dock_toggle_icon};
use super::root_key_context;
use crate::workspace::Workspace;
use crate::workspace::layout::DockPosition;

mod body;
mod listeners;

impl Workspace {
    /// Title bar, tab strip, panes and docks.
    pub(super) fn build_workspace_frame(
        &self,
        docks: DockFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let title_bar = self.frame_title_bar(&docks, window, cx);
        let body_layout = self.frame_body(&docks, window, cx);
        let focused_is_file = self.focused_is_file();
        let root = self.frame_root(self.frame_key_context(focused_is_file), cx);
        let root = self.frame_input_listeners(root, focused_is_file, cx);
        let root = Self::pane_and_tab_actions(root, cx);
        let root = listeners::question_key_listeners(root, cx);
        Self::panel_actions(root, cx)
            .child(title_bar)
            .child(body_layout)
    }

    // ── Title bar ──────────────────────────────────────
    // `title_bar::render` owns the row: the left inset (traffic lights on
    // macOS, plain margin elsewhere), the drag strip, and — where the
    // platform left no caption — the window controls.
    fn frame_title_bar(
        &self,
        docks: &DockFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let title_bar_bg = theme::current(cx).title_bar_bg;
        let left_dock_toggle = dock_toggle_icon(
            "toggle-left-dock",
            DockPosition::Left,
            docks.left_dock_open,
            cx,
            cx.listener(|this, _, window, cx| {
                this.on_toggle_left_dock(&crate::workspace::ToggleLeftDock, window, cx);
            }),
        );
        let trailing_dock_toggles = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(theme::DOCK_ICON_GROUP_GAP))
            .mr(px(theme::DOCK_ICON_GROUP_MR))
            .child(dock_toggle_icon(
                "toggle-bottom-dock",
                DockPosition::Bottom,
                docks.bottom_dock_open,
                cx,
                cx.listener(|this, _, window, cx| {
                    this.on_toggle_bottom_dock(&crate::workspace::ToggleBottomDock, window, cx);
                }),
            ))
            .child(dock_toggle_icon(
                "toggle-right-dock",
                DockPosition::Right,
                docks.right_dock_open,
                cx,
                cx.listener(|this, _, window, cx| {
                    this.on_toggle_right_dock(&crate::workspace::ToggleRightDock, window, cx);
                }),
            ));
        crate::title_bar::render(
            crate::title_bar::chrome_for_window(window),
            title_bar_bg,
            Some(left_dock_toggle.into_any_element()),
            Some(trailing_dock_toggles.into_any_element()),
            window,
            cx,
        )
    }

    /// Whether the keyboard's pane is a file viewer that routes file
    /// actions. Each open file pane carries its own search state; "the file
    /// viewer" for action-routing purposes is the one that currently has
    /// focus — never while a page hides it.
    fn focused_is_file(&self) -> bool {
        self.active_page().is_none() && self.focused_file_view().is_some()
    }

    /// Key contexts gate search/file-viewer actions on the focused pane's
    /// content.
    fn frame_key_context(&self, focused_is_file: bool) -> KeyContext {
        let focused_search_open = self
            .focused_file_view()
            .is_some_and(|fv| fv.search.is_some());
        let mut key_ctx = root_key_context();
        if focused_is_file {
            key_ctx.add("FileViewer");
            if focused_search_open {
                key_ctx.add("FileViewerSearch");
            }
        }
        key_ctx
    }
}
