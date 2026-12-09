use daruda_control_types::result::{
    AskDisposition, BriefSummary, ControlResult, FlowEntry, FlowInputEntry, FlowInputKind,
    FlowIssue, FlowOriginKind, InterruptCause, Listing, PaneAnswer, SendDisposition,
    StopDisposition,
};

use super::fixtures::{sample_lane, sample_summary};

/// Every variant, because `#[serde(tag = "kind")]` rejects some shapes at
/// *runtime* rather than at compile time — a tagged newtype wrapping a
/// sequence is the one that bit us. A test covering one variant proves
/// nothing about the others.
#[test]
fn every_result_variant_round_trips_through_json() {
    let target = sample_summary().target;
    let cases = [
        ControlResult::Listing(Listing {
            windows: Vec::new(),
            omitted: 3,
        }),
        ControlResult::Selected { target: None },
        ControlResult::Selected {
            target: Some(sample_summary()),
        },
        ControlResult::Sent {
            target,
            disposition: SendDisposition::Queued,
        },
        ControlResult::Sent {
            target,
            disposition: SendDisposition::HandledLocally,
        },
        ControlResult::Stopped {
            target,
            disposition: StopDisposition::Stopped,
        },
        ControlResult::FlowList {
            flows: vec![FlowEntry {
                name: "ship.yaml".into(),
                origin: FlowOriginKind::Repo,
                lane: sample_lane().target,
                profiles: vec!["fast".into()],
                inputs: vec![FlowInputEntry {
                    name: "pr".into(),
                    kind: FlowInputKind::Number,
                    description: None,
                    required: true,
                    default: None,
                    choices: Vec::new(),
                }],
            }],
        },
        ControlResult::FlowValidated {
            lane: sample_lane().target,
            issues: vec![FlowIssue {
                node: Some("design".into()),
                message: "unknown agent".into(),
            }],
        },
        ControlResult::FlowStarting {
            handle: "flow:run-1".parse().unwrap(),
            name: "ship.yaml".into(),
            origin: FlowOriginKind::Global,
            lane: sample_lane().target,
        },
        ControlResult::FlowResuming {
            handle: "flow:run-1".parse().unwrap(),
            name: "ship".into(),
            lane: sample_lane().target,
        },
        ControlResult::TaskStarted {
            task: "task-1".into(),
            handle: "task:task-1/exec-1".parse().unwrap(),
            lane: sample_lane().target,
            chat: Some(target),
        },
        ControlResult::FlowStopped {
            lane: sample_lane().target,
            disposition: StopDisposition::Stopped,
        },
        ControlResult::FlowStopped {
            lane: sample_lane().target,
            disposition: StopDisposition::AlreadyIdle,
        },
        ControlResult::Brief(BriefSummary {
            working: 1,
            awaiting_permission: 2,
            awaiting_answer: 0,
            error: 3,
            total: 6,
        }),
        ControlResult::Accepted {
            disposition: AskDisposition::Connecting,
        },
        ControlResult::Accepted {
            disposition: AskDisposition::Sent,
        },
        ControlResult::Accepted {
            disposition: AskDisposition::Queued,
        },
        ControlResult::Accepted {
            disposition: AskDisposition::HandledLocally,
        },
        ControlResult::LaneListing { lanes: Vec::new() },
        ControlResult::LaneListing {
            lanes: vec![sample_lane()],
        },
        ControlResult::LaneCreated {
            target: sample_lane().target,
            chat: target,
            agent: "claude".into(),
        },
        ControlResult::ChatCreated {
            target,
            agent: "codex-acp".into(),
        },
        ControlResult::Answer {
            target,
            answer: PaneAnswer::Text {
                text: "the reply".into(),
            },
        },
        ControlResult::Answer {
            target,
            answer: PaneAnswer::NoAnswer,
        },
        ControlResult::Answer {
            target,
            answer: PaneAnswer::Failed,
        },
        ControlResult::Answer {
            target,
            answer: PaneAnswer::Interrupted {
                cause: InterruptCause::User,
            },
        },
        ControlResult::Answer {
            target,
            answer: PaneAnswer::Interrupted {
                cause: InterruptCause::ExtraUsage {
                    resets_at: Some(1_791_340_200),
                },
            },
        },
        ControlResult::Answer {
            target,
            answer: PaneAnswer::Queued,
        },
        ControlResult::Answer {
            target,
            answer: PaneAnswer::StillWorking,
        },
        ControlResult::Transcript { target, text: None },
        ControlResult::Transcript {
            target,
            text: Some("the answer".into()),
        },
    ];
    for case in cases {
        let json =
            serde_json::to_string(&case).unwrap_or_else(|e| panic!("serialize {case:?}: {e}"));
        let back: ControlResult =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("deserialize {json}: {e}"));
        assert_eq!(back, case);
    }
}
