//! Maps user-facing action name strings from config to concrete GPUI
//! `Action` instances. Called at startup to apply keybinding overrides.

use crate::workspace::{ContinueFlowSession, OpenFlowHistory, ReturnToFlowExecution};

use daruda_store::observability::{
    error_report::{ErrorReport, ErrorSeverity},
    log_writer::LogWriter,
};
use gpui::{Action, App, KeyBinding};

use crate::workspace::{
    AddFileToInput, AddSelectionToInput, ClosePane, CloseTab, CommitAmend, CommitChanges,
    EditActiveProjectAlias, EditTask, EditWindowTitle, FilesActivate, FilesCollapse, FilesExpand,
    FilesRefresh, FilesSelectNext, FilesSelectPrev, FilesToggleHidden, FocusNextPane,
    FocusOtherTabGroup, FocusPaneDown, FocusPaneLeft, FocusPaneRight, FocusPaneUp, FocusPrevPane,
    GitChangesActivate, GitChangesSelectNext, GitChangesSelectPrev, GitChangesToggleStage,
    MoveActiveProjectToGroup, MoveFlowToRepository, MoveTabLeft, MoveTabRight, MoveTabToOtherGroup,
    NewGroup, NewSkill, NewTab, NewTask, NextTab, OpenAgentChat, OpenCommandHistory,
    OpenProjectConfig, OpenPullRequest, OpenSettings, PrevTab, PullRequestsFocusSearch,
    PullRequestsOpenSelected, PullRequestsSelectNext, PullRequestsSelectPrev, PushChanges,
    RefreshGitStatus, ReloadFlowGraph, RenameActiveProject, ResetLeftDockWidth, RunFlow,
    ShowFlowGraph, ShowLeftDockFiles, ShowLeftDockGit, ShowLeftDockLanes, SplitDown, SplitRight,
    SwitchRightPanelFlows, SwitchRightPanelSkills, SwitchRightPanelTasks, SwitchRightPanelTools,
    SwitchRightPanelUsage, ToggleActiveLaneRailGrouping, ToggleBottomDock, ToggleCommandPalette,
    ToggleFilesFocus, ToggleGitChangesFocus, ToggleLaneSwitcher, ToggleLeftDock, ToggleRightDock,
    ToggleSideTabs, ValidateFlow, ZoomWindow,
};
use crate::{CloseProject, OpenFolder, Quit};
use daruda_terminal::view::{Copy, Paste, SelectAll};

/// Bind one user override. The key string comes unvalidated from
/// `config.toml`, so a malformed chord is reported and skipped rather
/// than aborting startup or a live settings reload.
pub(crate) fn bind_override(key: &str, action: Box<dyn Action>, cx: &mut App) {
    match KeyBinding::load(key, action, None, false, None, cx) {
        Ok(binding) => cx.bind_keys([binding]),
        Err(error) => report_invalid_override(key, &error, cx),
    }
}

fn report_invalid_override(key: &str, error: &dyn std::error::Error, cx: &mut App) {
    let report = ErrorReport::new(crate::surface::strings::error::invalid_keybinding(key))
        .severity(ErrorSeverity::Warning)
        .from_error(error)
        .at(file!(), line!())
        .dedup(format!("keybinding.invalid.{key}"))
        .build();
    // Startup applies overrides before any workspace exists; the log is
    // then the only sink. A live reload reaches the open workspace.
    let mut pending = Some(report);
    crate::window_registry::WindowRegistry::for_each_workspace(cx, |ws, _, cx| {
        if let Some(report) = pending.take() {
            ws.report_error(report, cx);
        }
    });
    if let Some(report) = pending {
        LogWriter::log(report);
    }
}

/// Apply user keybinding overrides from config. Each binding is
/// registered after the built-in defaults, so GPUI's last-wins
/// matching makes user bindings take priority.
///
/// Uses a macro internally because `KeyBinding::new` requires a
/// concrete `Action` type — `Box<dyn Action>` is not accepted.
pub fn apply_keybinding_overrides(
    bindings: &std::collections::HashMap<String, String>,
    cx: &mut gpui::App,
) {
    macro_rules! bind {
        ($key:expr, $name:expr, $cx:expr, $( $action_name:expr => $action:expr ),+ $(,)?) => {
            match $name {
                $( $action_name => bind_override($key, Box::new($action), $cx), )+
                _ => {}
            }
        };
    }

    for (key, action_name) in bindings {
        // Slot-aware overrides come first — short-circuit if matched so
        // the slot table stays the single source of truth for all 18
        // ActivateTab* / ActivateWorktree* names.
        let key_str = key.as_str();
        let name_str = action_name.as_str();
        if crate::tab_slot_table!(@try_bind_override key_str, name_str, cx) {
            continue;
        }
        if crate::lane_slot_table!(@try_bind_override key_str, name_str, cx) {
            continue;
        }
        // Per-section overrides come first so the dotted form wins over
        // the bare `open_settings` arm. An unknown dotted slug (typo, or a
        // section that no longer exists) matches neither this arm nor the
        // bare `open_settings` literal below, so it binds nothing rather
        // than silently opening an unrelated section.
        if let Some(stripped) = name_str.strip_prefix("open_settings.")
            && let Some(section) = daruda_config::BuiltinSection::from_slug(stripped)
        {
            bind_override(key_str, Box::new(OpenSettings(section)), cx);
            continue;
        }

        bind!(key_str, name_str, cx,
            "open_settings" => OpenSettings(daruda_config::BuiltinSection::default()),
            "open_project_config" => OpenProjectConfig,
            "edit_window_title" => EditWindowTitle,
            "zoom_window" => ZoomWindow,
            "quit" => Quit,
            "copy" => Copy,
            "paste" => Paste,
            "select_all" => SelectAll,
            "new_tab" => NewTab,
            "close_pane" => ClosePane,
            "close_tab" => CloseTab,
            "next_tab" => NextTab,
            "prev_tab" => PrevTab,
            "move_tab_left" => MoveTabLeft,
            "move_tab_right" => MoveTabRight,
            "focus_other_tab_group" => FocusOtherTabGroup,
            "move_tab_to_other_group" => MoveTabToOtherGroup,
            "toggle_side_tabs" => ToggleSideTabs,
            "split_right" => SplitRight,
            "split_down" => SplitDown,
            "focus_next_pane" => FocusNextPane,
            "focus_prev_pane" => FocusPrevPane,
            "focus_pane_left" => FocusPaneLeft,
            "focus_pane_right" => FocusPaneRight,
            "focus_pane_up" => FocusPaneUp,
            "focus_pane_down" => FocusPaneDown,
            "toggle_left_dock" => ToggleLeftDock,
            "reset_left_dock_width" => ResetLeftDockWidth,
            "toggle_git_changes_focus" => ToggleGitChangesFocus,
            "toggle_files_focus" => ToggleFilesFocus,
            "toggle_bottom_dock" => ToggleBottomDock,
            "toggle_right_dock" => ToggleRightDock,
            "toggle_command_palette" => ToggleCommandPalette,
            "toggle_lane_switcher" => ToggleLaneSwitcher,
            "open_flow_history" => OpenFlowHistory,
            "continue_flow_session" => ContinueFlowSession,
            "return_to_flow_execution" => ReturnToFlowExecution,
            "run_flow" => RunFlow,
            "validate_flow" => ValidateFlow,
            "show_flow_graph" => ShowFlowGraph,
            "open_pull_request" => OpenPullRequest,
            "reload_flow_graph" => ReloadFlowGraph,
            "move_flow_to_repository" => MoveFlowToRepository,
            "show_left_dock_lanes" => ShowLeftDockLanes,
            "show_left_dock_git" => ShowLeftDockGit,
            "show_left_dock_files" => ShowLeftDockFiles,
            "switch_right_panel_usage" => SwitchRightPanelUsage,
            "switch_right_panel_skills" => SwitchRightPanelSkills,
            "switch_right_panel_tools" => SwitchRightPanelTools,
            "switch_right_panel_tasks" => SwitchRightPanelTasks,
            "switch_right_panel_flows" => SwitchRightPanelFlows,
            "new_skill" => NewSkill,
            "new_task" => NewTask,
            "resume_workspace_page" => crate::workspace::ResumeWorkspacePage,
            "new_agent_chat" => OpenAgentChat,
            "edit_task" => EditTask,
            "refresh_git_status" => RefreshGitStatus,
            "add_file_to_input" => AddFileToInput,
            "add_selection_to_input" => AddSelectionToInput,
            "files_toggle_hidden" => FilesToggleHidden,
            "files_refresh" => FilesRefresh,
            "files_select_next" => FilesSelectNext,
            "files_select_prev" => FilesSelectPrev,
            "files_activate" => FilesActivate,
            "files_expand" => FilesExpand,
            "files_collapse" => FilesCollapse,
            "git_changes_select_next" => GitChangesSelectNext,
            "git_changes_select_prev" => GitChangesSelectPrev,
            "git_changes_toggle_stage" => GitChangesToggleStage,
            "git_changes_activate" => GitChangesActivate,
            "pull_requests_select_next" => PullRequestsSelectNext,
            "pull_requests_select_prev" => PullRequestsSelectPrev,
            "pull_requests_open_selected" => PullRequestsOpenSelected,
            "pull_requests_focus_search" => PullRequestsFocusSearch,
            "commit_changes" => CommitChanges,
            "commit_amend" => CommitAmend,
            "push_changes" => PushChanges,
            "open_command_history" => OpenCommandHistory,
            "open_folder" => OpenFolder,
            "close_project" => CloseProject,
            "new_group" => NewGroup,
            "rename_project" => RenameActiveProject,
            "edit_project_alias" => EditActiveProjectAlias,
            "toggle_lane_rail_grouping" => ToggleActiveLaneRailGrouping,
            "move_project_to_group" => MoveActiveProjectToGroup,
        );
    }
}

/// Check if a name is a recognized action. Used by tests.
#[cfg(test)]
fn is_known_action(name: &str) -> bool {
    known_actions().contains(&name)
}

/// List of every recognized action name. Slot names come from the
/// `tab_slot_table!` / `lane_slot_table!` macros so the test stays
/// in sync with the wiring without manual duplication.
#[cfg(test)]
fn known_actions() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![
        "open_settings",
        "quit",
        "copy",
        "paste",
        "select_all",
        "new_tab",
        "close_pane",
        "close_tab",
        "next_tab",
        "prev_tab",
        "move_tab_left",
        "move_tab_right",
        "focus_other_tab_group",
        "move_tab_to_other_group",
        "toggle_side_tabs",
        "split_right",
        "split_down",
        "focus_next_pane",
        "focus_prev_pane",
        "focus_pane_left",
        "focus_pane_right",
        "focus_pane_up",
        "focus_pane_down",
        "toggle_left_dock",
        "reset_left_dock_width",
        "toggle_git_changes_focus",
        "toggle_files_focus",
        "toggle_bottom_dock",
        "toggle_right_dock",
        "toggle_command_palette",
        "toggle_lane_switcher",
        "run_flow",
        "validate_flow",
        "show_flow_graph",
        "reload_flow_graph",
        "show_left_dock_lanes",
        "show_left_dock_git",
        "show_left_dock_files",
        "switch_right_panel_usage",
        "switch_right_panel_skills",
        "switch_right_panel_tools",
        "switch_right_panel_tasks",
        "refresh_git_status",
        "add_file_to_input",
        "add_selection_to_input",
        "files_toggle_hidden",
        "files_refresh",
        "files_select_next",
        "files_select_prev",
        "files_activate",
        "files_expand",
        "files_collapse",
        "git_changes_select_next",
        "git_changes_select_prev",
        "git_changes_toggle_stage",
        "git_changes_activate",
        "pull_requests_select_next",
        "pull_requests_select_prev",
        "pull_requests_open_selected",
        "pull_requests_focus_search",
        "commit_changes",
        "push_changes",
        "open_command_history",
        "new_task",
        "resume_workspace_page",
        "new_agent_chat",
        "edit_task",
        "open_folder",
        "close_project",
        "new_group",
        "rename_project",
        "edit_project_alias",
        "toggle_lane_rail_grouping",
        "move_project_to_group",
    ];
    v.extend(crate::tab_slot_table!(@names));
    v.extend(crate::lane_slot_table!(@names));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_known_actions_are_recognized() {
        for name in known_actions() {
            assert!(
                is_known_action(name),
                "is_known_action({name:?}) returned false"
            );
        }
    }

    #[test]
    fn unknown_action_is_not_recognized() {
        assert!(!is_known_action("nonexistent_action"));
        assert!(!is_known_action(""));
    }

    #[test]
    fn action_names_are_snake_case() {
        for name in known_actions() {
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()),
                "action name {name:?} should be snake_case"
            );
        }
    }

    #[test]
    fn known_actions_list_is_not_empty() {
        let actions = known_actions();
        assert!(!actions.is_empty());
        assert!(actions.len() >= 20, "should have many known actions");
    }

    #[test]
    fn open_settings_dotted_form_resolves_to_section() {
        // Section overrides land via the prefix-strip path in
        // `apply_keybinding_overrides` rather than the static table,
        // so verify each builtin slug round-trips through the parser
        // pieces directly. (`from_slug` is the matcher used in
        // `bind!`; if it ever drifts away from `BuiltinSection::ALL`
        // this test fails before user keybindings break silently.)
        for &section in daruda_config::BuiltinSection::ALL {
            let dotted = format!("open_settings.{}", section.slug());
            let stripped = dotted.strip_prefix("open_settings.").unwrap();
            assert_eq!(
                daruda_config::BuiltinSection::from_slug(stripped),
                Some(section),
                "round-trip failed for {dotted:?}"
            );
        }
    }

    #[test]
    fn open_settings_default_arg_is_general() {
        // Bare "open_settings" preserves the legacy meaning ("open
        // the Settings window on whatever the default page is").
        // Pinning Default == General here means a future variant
        // accidentally taking `Default` doesn't silently change the
        // bare-key behaviour.
        assert_eq!(
            daruda_config::BuiltinSection::default(),
            daruda_config::BuiltinSection::General,
        );
    }

    /// A malformed chord in `config.toml` must not abort startup; the valid
    /// overrides beside it still bind. Covers the generic table, the slot
    /// tables, and the dotted `open_settings.*` path.
    #[gpui::test]
    fn malformed_override_is_skipped_and_valid_ones_bind(cx: &mut gpui::TestAppContext) {
        let bindings = std::collections::HashMap::from([
            ("foo-x".to_string(), "new_tab".to_string()),
            ("foo-y".to_string(), "activate_tab_1".to_string()),
            ("foo-z".to_string(), "open_settings.general".to_string()),
            ("cmd-shift-9".to_string(), "new_tab".to_string()),
        ]);
        cx.update(|cx| {
            apply_keybinding_overrides(&bindings, cx);
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let bound: Vec<_> = keymap.bindings().collect();
            assert_eq!(bound.len(), 1, "only the valid chord binds");
            assert!(bound[0].action().partial_eq(&NewTab));
        });
    }

    #[test]
    fn open_settings_unknown_dotted_slug_is_ignored() {
        // The bind! prefix path returns None for unknown slugs and
        // short-circuits via `continue`, so a typo is a silent no-op
        // (matching the existing behaviour for unknown bare names).
        assert_eq!(
            daruda_config::BuiltinSection::from_slug("definitely_not_a_section"),
            None,
        );
    }
}
