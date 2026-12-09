use daruda_control_types::result::LaneHandle;
use daruda_store::project::WorkspaceUuid;

/// The wire key stays `worktree`, and both spellings deserialize — a
/// caller copying a listing row back must not have to translate it.
#[test]
fn a_lane_handle_serializes_with_the_persisted_key_name() {
    let handle = LaneHandle {
        workspace: WorkspaceUuid::new(),
        project: 1,
        lane: 2,
    };
    let json = serde_json::to_value(handle).expect("serialize");
    assert_eq!(json["worktree"], 2);
    assert!(json.get("lane").is_none());
    assert_eq!(
        serde_json::from_value::<LaneHandle>(json).expect("deserialize"),
        handle
    );

    let aliased = serde_json::json!({
        "workspace": handle.workspace,
        "project": 1,
        "lane": 2,
    });
    assert_eq!(
        serde_json::from_value::<LaneHandle>(aliased).expect("alias"),
        handle
    );
}

/// The whole point of the type: two windows produce distinguishable
/// handles for the same window-local ref.
#[test]
fn two_windows_produce_different_handles_for_the_same_local_ref() {
    let local = daruda_store::project::LaneRef {
        project: 0,
        lane: 0,
    };
    let a = LaneHandle::new(WorkspaceUuid::new(), local);
    let b = LaneHandle::new(WorkspaceUuid::new(), local);
    assert_ne!(a, b);
    assert_eq!(a.lane_ref(), b.lane_ref(), "the local halves do match");
}
