//! Values several result topics build their cases from.

use daruda_control_types::PaneRef;
use daruda_control_types::result::{Activity, ChatSummary, Health, LaneEntry, LaneHandle};
use daruda_store::project::WorkspaceUuid;

pub(super) fn sample_lane() -> LaneEntry {
    LaneEntry {
        target: LaneHandle {
            workspace: WorkspaceUuid::new(),
            project: 1,
            lane: 2,
        },
        project: "daruda".into(),
        name: "fix-picker".into(),
        is_active: true,
        chats: 2,
    }
}

pub(super) fn sample_summary() -> ChatSummary {
    ChatSummary {
        target: PaneRef {
            workspace: WorkspaceUuid::new(),
            pane: 7,
        },
        agent: "codex-acp".into(),
        agent_name: "Codex".into(),
        is_active_lane: true,
        activity: Activity::AwaitingPermission,
        health: Health::Ok,
        unread: true,
        title: Some("restore picker invariants".into()),
        last_activity: Some(1_757_000_000),
        tab_name: None,
    }
}
