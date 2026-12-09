use daruda_control_types::result::{
    ControlError, FlowInputProblem, FlowInputProblemKind, FlowNotStartedReason, LaneHandle,
    NotResumableReason,
};
use daruda_control_types::runs::RunHandle;

/// Every variant, for the reason `every_result_variant_round_trips_through_json`
/// covers every result: `#[serde(tag = "code")]` rejects some shapes only at
/// runtime.
#[test]
fn every_error_variant_round_trips_through_json() {
    let cases = [
        ControlError::OrdinalNotFound { ordinal: 4 },
        ControlError::NoTargetSelected,
        ControlError::TargetGone,
        ControlError::FlowNotFound {
            name: "nope".into(),
        },
        ControlError::FlowLocked {
            name: "ship.yaml".into(),
            held_by: None,
        },
        ControlError::FlowLocked {
            name: "ship.yaml".into(),
            held_by: Some(RunHandle::Flow {
                run_id: "20261020-1123-0002".into(),
            }),
        },
        ControlError::FlowRefused {
            name: "ship.yaml".into(),
        },
        ControlError::FlowNotStarted {
            name: "ship.yaml".into(),
            reason: FlowNotStartedReason::NoLane,
        },
        ControlError::FlowNotStarted {
            name: "ship.yaml".into(),
            reason: FlowNotStartedReason::SessionHostUnusable {
                agent: "claude".into(),
            },
        },
        ControlError::FlowNeedsInteraction {
            name: "ship.yaml".into(),
        },
        ControlError::FlowUnknownProfile {
            name: "ship.yaml".into(),
            profile: "slow".into(),
        },
        ControlError::FlowInputsRefused {
            name: "review.yaml".into(),
            problems: vec![FlowInputProblem {
                input: "pr".into(),
                problem: FlowInputProblemKind::Missing,
            }],
        },
        ControlError::RunMismatch,
        ControlError::FlowRunNotFound,
        ControlError::FlowRunNotResumable {
            name: "ship".into(),
            reason: NotResumableReason::NeverStarted,
        },
        ControlError::NoActiveLane,
        ControlError::OrchestratorDisabled,
        ControlError::OrchestratorUnresolvable,
        ControlError::OrchestratorUnavailable,
        ControlError::TaskBranchTaken,
        ControlError::ApprovalRefused,
        ControlError::ApprovalTimedOut,
        ControlError::AgentLimitReached,
        ControlError::QueueFull,
        ControlError::SelfTargetRefused,
        ControlError::LaneCreateBusy,
        ControlError::LaneCreateFailed {
            detail: "fatal: a branch named 'main' already exists".into(),
        },
        ControlError::LaneNameInvalid,
        ControlError::ApprovalUnavailable,
        ControlError::ApprovalsPending,
        ControlError::AgentUnavailable,
        ControlError::ApprovalStale,
        ControlError::TaskStartFailedWorktreeKept {
            worktree: LaneHandle {
                workspace: daruda_store::project::WorkspaceUuid::new(),
                project: 1,
                lane: 2,
            },
            detail: "the prompt never reached the pane".into(),
        },
        ControlError::WorktreeUnregistered {
            path: "/repo/.worktrees/feat".into(),
            detail: "the project closed before the worktree was registered".into(),
        },
        ControlError::TaskNotRecorded {
            detail: "the task log is read-only".into(),
        },
    ];
    for case in cases {
        let json =
            serde_json::to_string(&case).unwrap_or_else(|e| panic!("serialize {case:?}: {e}"));
        let back: ControlError =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("deserialize {json}: {e}"));
        assert_eq!(back, case);
        assert!(!case.to_string().is_empty(), "every error has a diagnostic");
    }
}

/// A refused flow start answers with stable codes, never prose: the MCP
/// caller branches on `reason.kind`, and the phone localizes from it.
#[test]
fn flow_not_started_carries_a_coded_reason() {
    let error = ControlError::FlowNotStarted {
        name: "ship.yaml".into(),
        reason: FlowNotStartedReason::SessionHostUnusable {
            agent: "claude".into(),
        },
    };
    let json = serde_json::to_value(&error).expect("serialize");
    assert_eq!(
        json,
        serde_json::json!({
            "code": "flow_not_started",
            "name": "ship.yaml",
            "reason": { "kind": "session_host_unusable", "agent": "claude" },
        })
    );
    let unit = serde_json::to_value(FlowNotStartedReason::NoLane).expect("serialize");
    assert_eq!(unit, serde_json::json!({ "kind": "no_lane" }));
}

/// A refused resume says why in a code the orchestrator branches on: a
/// running run is waited for, an ended one is not resumed, and one that never
/// started a node is started again.
#[test]
fn a_refused_resume_carries_a_coded_reason() {
    for (reason, wire) in [
        (NotResumableReason::Running, "running"),
        (NotResumableReason::Ended, "ended"),
        (NotResumableReason::NeverStarted, "never_started"),
        (NotResumableReason::Unknown, "unknown"),
    ] {
        let error = ControlError::FlowRunNotResumable {
            name: "ship".into(),
            reason,
        };
        assert_eq!(
            serde_json::to_value(&error).expect("serialize"),
            serde_json::json!({
                "code": "flow_run_not_resumable",
                "name": "ship",
                "reason": wire,
            })
        );
    }
    assert_eq!(
        serde_json::to_value(ControlError::FlowRunNotFound).expect("serialize"),
        serde_json::json!({ "code": "flow_run_not_found" })
    );
}

/// The holder travels as the same `flow:<run-id>` handle daruda_flow_stop
/// takes, and a payload written before the field existed still reads.
#[test]
fn flow_locked_names_its_holder_as_a_handle() {
    let error = ControlError::FlowLocked {
        name: "ship.yaml".into(),
        held_by: Some(RunHandle::Flow {
            run_id: "r1".into(),
        }),
    };
    let wire = serde_json::to_value(&error).expect("serializes");
    assert_eq!(wire["code"], "flow_locked");
    assert_eq!(wire["held_by"], "flow:r1");
    assert_eq!(
        error.to_string(),
        "flow already running: ship.yaml (held by flow:r1)"
    );

    let old: ControlError =
        serde_json::from_value(serde_json::json!({"code": "flow_locked", "name": "ship.yaml"}))
            .expect("an older payload still reads");
    assert_eq!(
        old,
        ControlError::FlowLocked {
            name: "ship.yaml".into(),
            held_by: None,
        }
    );
    let unknown = serde_json::to_value(&old).expect("serializes");
    assert!(unknown.get("held_by").is_none(), "{unknown}");
}

#[test]
fn an_inputs_refusal_names_each_problem() {
    let error = ControlError::FlowInputsRefused {
        name: "review.yaml".into(),
        problems: vec![
            FlowInputProblem {
                input: "pr".into(),
                problem: FlowInputProblemKind::Missing,
            },
            FlowInputProblem {
                input: "focus".into(),
                problem: FlowInputProblemKind::Invalid,
            },
        ],
    };
    assert_eq!(
        error.to_string(),
        "flow review.yaml refused its inputs: pr is required; focus has a value its type refuses"
    );
}
