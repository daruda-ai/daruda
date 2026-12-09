//! The frame root's listeners: keyboard and mouse routing, then the
//! workspace's action handlers grouped by the area they act on.

use gpui::{Context, KeyDownEvent, MouseButton, prelude::*};

use crate::workspace::{FileViewerSearchNext, FileViewerSearchPrev, SaveFilePane, Workspace};

impl Workspace {
    /// Keyboard routing for files, pages and overlays, the file-action
    /// commands, and the frame's mouse tracking.
    pub(super) fn frame_input_listeners(
        &self,
        root: gpui::Div,
        focused_is_file: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        root.on_action(
            cx.listener(|ws, _: &crate::workspace::AddFileToInput, window, cx| {
                ws.add_focused_file_to_input(false, window, cx)
            }),
        )
        .on_action(cx.listener(
            |ws, _: &crate::workspace::AddSelectionToInput, window, cx| {
                ws.add_focused_file_to_input(true, window, cx)
            },
        ))
        .capture_key_down(cx.listener(|ws, event: &KeyDownEvent, _, cx| {
            ws.dismiss_file_action_on_escape(event, cx)
        }))
        // Search actions — context-gated via KeyBinding context strings in main.rs.
        .on_action(cx.listener(|this, _: &SaveFilePane, window, cx| {
            this.save_focused_file_pane(window, cx);
        }))
        .on_action(cx.listener(Self::on_file_view_search_open))
        .on_action(cx.listener(|this, _: &FileViewerSearchNext, _window, cx| {
            this.file_view_search_next(cx);
        }))
        .on_action(cx.listener(|this, _: &FileViewerSearchPrev, _window, cx| {
            this.file_view_search_prev(cx);
        }))
        .when(self.active_page().is_some(), |el| {
            el.on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.on_page_key_down(ev, window, cx)
            }))
        })
        // Keyboard shortcuts when the focused pane is a file viewer.
        // The per-pane Input handles its own typing; this `on_key_down`
        // owns the panel-level shortcuts (close pane, search close,
        // copy / select-all when no input is focused).
        .when(focused_is_file, |el| {
            el.on_key_down(cx.listener(Self::on_file_view_key_down))
        })
        // The three overlay key interceptors below all capture rather than
        // bubble: key events dispatch to the focused element first, and
        // while an overlay is open that is still the terminal — which
        // forwards every arrow and character to its PTY before the root
        // ever sees them. Capture runs root → leaf, so these intercept,
        // and each handler's `stop_propagation` keeps the keystroke out of
        // the shell.
        .when(self.overlays.palette.is_open, |el| {
            el.capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.on_palette_key(ev, window, cx)
            }))
        })
        .when(self.overlays.lane_switcher.is_open, |el| {
            el.capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.on_lane_switcher_key(ev, window, cx)
            }))
        })
        .when(self.overlays.flow_picker.is_open(), |el| {
            el.capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.on_flow_picker_key(ev, window, cx)
            }))
        })
        .on_mouse_move(cx.listener(Self::on_frame_mouse_move))
        // Bubble phase, so every `on_drop` has already had its shot and a
        // consumed drop stopped propagation (gpui `div.rs`). Reaching
        // here means the release hit no drop target at all.
        .on_mouse_up(MouseButton::Left, cx.listener(Self::on_frame_left_mouse_up))
    }

    /// Tab, pane and tab-group commands.
    pub(super) fn pane_and_tab_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let root = root
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_close_pane))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_split_right))
            .on_action(cx.listener(Self::on_split_down))
            .on_action(cx.listener(Self::on_focus_next_pane))
            .on_action(cx.listener(Self::on_focus_prev_pane))
            .on_action(cx.listener(Self::on_focus_pane_left))
            .on_action(cx.listener(Self::on_focus_pane_right))
            .on_action(cx.listener(Self::on_focus_pane_up))
            .on_action(cx.listener(Self::on_focus_pane_down))
            .on_action(cx.listener(Self::on_move_tab_left))
            .on_action(cx.listener(Self::on_move_tab_right))
            .on_action(cx.listener(Self::on_focus_other_tab_group))
            .on_action(cx.listener(Self::on_move_tab_to_other_group))
            .on_action(cx.listener(Self::on_toggle_side_tabs));
        // Cmd+1..9 tab quick-switch + Cmd+Ctrl+1..9 lane quick-switch —
        // each slot is one macro line in `slot_actions.rs`.
        let root = crate::tab_slot_table!(@register_listeners cx, root);
        crate::lane_slot_table!(@register_listeners cx, root)
    }

    /// Dock, panel, flow, git, file-tree, pull-request and project commands.
    pub(super) fn panel_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(Self::on_toggle_left_dock))
            .on_action(cx.listener(Self::on_reset_left_dock_width))
            .on_action(cx.listener(Self::on_toggle_git_changes_focus))
            .on_action(cx.listener(Self::on_toggle_files_focus))
            .on_action(cx.listener(Self::on_toggle_bottom_dock))
            .on_action(cx.listener(Self::on_toggle_right_dock))
            .on_action(cx.listener(Self::on_toggle_command_palette))
            .on_action(cx.listener(Self::on_toggle_lane_switcher))
            .on_action(cx.listener(Self::on_open_flow_history))
            .on_action(cx.listener(Self::on_continue_flow_session))
            .on_action(cx.listener(Self::on_return_to_flow_execution))
            .on_action(cx.listener(Self::on_run_flow))
            .on_action(cx.listener(Self::on_validate_flow))
            .on_action(cx.listener(Self::on_show_flow_graph))
            .on_action(cx.listener(Self::on_reload_flow_graph))
            .on_action(cx.listener(Self::on_move_flow_to_repository))
            .on_action(cx.listener(Self::on_show_left_dock_worktrees))
            .on_action(cx.listener(Self::on_show_left_dock_git))
            .on_action(cx.listener(Self::on_show_left_dock_files))
            .on_action(cx.listener(Self::on_switch_right_panel_usage))
            .on_action(cx.listener(Self::on_switch_right_panel_skills))
            .on_action(cx.listener(Self::on_switch_right_panel_tools))
            .on_action(cx.listener(Self::on_switch_right_panel_tasks))
            .on_action(cx.listener(Self::on_switch_right_panel_flows))
            .on_action(cx.listener(Self::on_new_skill))
            .on_action(cx.listener(Self::on_new_task))
            .on_action(cx.listener(Self::on_resume_workspace_page))
            .on_action(cx.listener(Self::on_open_agent_chat))
            .on_action(cx.listener(Self::on_edit_task))
            .on_action(cx.listener(Self::on_focus_skill_search))
            .on_action(cx.listener(Self::on_invoke_skill_palette))
            .on_action(cx.listener(Self::on_refresh_git_status_action))
            .on_action(cx.listener(Self::on_commit_changes))
            .on_action(cx.listener(Self::on_commit_amend_action))
            .on_action(cx.listener(Self::on_push_changes))
            .on_action(cx.listener(Self::on_fetch_action))
            .on_action(cx.listener(Self::on_pull_action))
            .on_action(cx.listener(Self::on_files_toggle_hidden))
            .on_action(cx.listener(Self::on_files_select_next))
            .on_action(cx.listener(Self::on_files_select_prev))
            .on_action(cx.listener(Self::on_files_activate))
            .on_action(cx.listener(Self::on_files_expand))
            .on_action(cx.listener(Self::on_files_collapse))
            .on_action(cx.listener(Self::on_files_refresh))
            .on_action(cx.listener(Self::on_git_changes_select_next))
            .on_action(cx.listener(Self::on_git_changes_select_prev))
            .on_action(cx.listener(Self::on_git_changes_toggle_stage))
            .on_action(cx.listener(Self::on_git_changes_activate))
            .on_action(cx.listener(Self::on_pull_requests_select_next))
            .on_action(cx.listener(Self::on_pull_requests_select_prev))
            .on_action(cx.listener(Self::on_pull_requests_open_selected))
            .on_action(cx.listener(Self::on_pull_requests_focus_search))
            .on_action(cx.listener(Self::on_open_pull_request))
            .on_action(cx.listener(Self::on_switch_pane_account))
            .on_action(cx.listener(Self::on_open_project_config))
            .on_action(cx.listener(Self::on_install_agent_hooks))
            .on_action(cx.listener(Self::on_uninstall_agent_hooks))
            .on_action(cx.listener(Self::on_run_macro_by_shortcut))
            .on_action(cx.listener(Self::on_edit_window_title))
            .on_action(cx.listener(Self::on_open_command_history))
            .on_action(cx.listener(Self::on_close_other_tabs))
            .on_action(cx.listener(Self::on_close_tabs_to_right))
            .on_action(cx.listener(Self::on_toggle_zoom_pane))
            .on_action(cx.listener(Self::on_new_group))
            .on_action(cx.listener(Self::on_rename_active_project))
            .on_action(cx.listener(Self::on_edit_active_project_alias))
            .on_action(cx.listener(Self::on_toggle_active_lane_rail_grouping))
            .on_action(cx.listener(Self::on_move_active_project_to_group))
    }
}

/// The composer's question keys. `terminal_input` scopes their bindings to
/// its answer context; each listener re-checks and propagates what the
/// question does not take.
pub(super) fn question_key_listeners(root: gpui::Div, cx: &mut Context<Workspace>) -> gpui::Div {
    use crate::workspace::main_area::bottom_dock::question_keys_ops::QuestionKey as Key;
    use crate::workspace::{
        QuestionNextField, QuestionPick1, QuestionPick2, QuestionPick3, QuestionPick4,
        QuestionPick5, QuestionPick6, QuestionPick7, QuestionPick8, QuestionPick9,
        QuestionPrevField, QuestionToggle,
    };
    root.on_action(cx.listener(|ws, _: &QuestionPick1, w, cx| ws.question_key(Key::Pick(1), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick2, w, cx| ws.question_key(Key::Pick(2), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick3, w, cx| ws.question_key(Key::Pick(3), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick4, w, cx| ws.question_key(Key::Pick(4), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick5, w, cx| ws.question_key(Key::Pick(5), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick6, w, cx| ws.question_key(Key::Pick(6), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick7, w, cx| ws.question_key(Key::Pick(7), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick8, w, cx| ws.question_key(Key::Pick(8), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionPick9, w, cx| ws.question_key(Key::Pick(9), w, cx)))
        .on_action(cx.listener(|ws, _: &QuestionToggle, w, cx| ws.question_key(Key::Toggle, w, cx)))
        .on_action(
            cx.listener(|ws, _: &QuestionNextField, w, cx| ws.question_key(Key::NextField, w, cx)),
        )
        .on_action(
            cx.listener(|ws, _: &QuestionPrevField, w, cx| ws.question_key(Key::PrevField, w, cx)),
        )
}
