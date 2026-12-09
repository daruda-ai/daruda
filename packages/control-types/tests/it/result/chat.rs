use daruda_control_types::result::{
    Activity, AskDisposition, InterruptCause, LaneGroup, Listing, PaneAnswer, ProjectGroup,
    SendDisposition, WindowGroup, ask_disposition,
};

use super::fixtures::sample_summary;

/// Each activity has a fixed wire name: a caller tells a question from a
/// permission by it.
#[test]
fn every_activity_has_its_wire_name() {
    for (activity, wire) in [
        (Activity::Idle, "idle"),
        (Activity::Working, "working"),
        (Activity::AwaitingPermission, "awaiting_permission"),
        (Activity::AwaitingAnswer, "awaiting_answer"),
    ] {
        assert_eq!(serde_json::to_value(activity).unwrap(), wire);
    }
}

#[test]
fn listing_round_trips_through_json() {
    let listing = Listing {
        windows: vec![WindowGroup {
            index: 0,
            projects: vec![ProjectGroup {
                name: "daruda".into(),
                lanes: vec![LaneGroup {
                    name: "fix-picker".into(),
                    chats: vec![sample_summary()],
                }],
            }],
        }],
        omitted: 0,
    };
    let json = serde_json::to_string(&listing).expect("serialize");
    let back: Listing = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, listing);
}

#[test]
fn missing_last_activity_is_absent_not_zero() {
    let mut s = sample_summary();
    s.last_activity = None;
    let json = serde_json::to_string(&s).expect("serialize");
    assert!(
        !json.contains("last_activity"),
        "None must not serialize as 0: {json}"
    );
}

#[test]
fn ask_disposition_ranks_no_answer_over_a_cold_start() {
    use AskDisposition as A;
    use SendDisposition as S;
    assert_eq!(ask_disposition(true, S::Queued), A::Connecting);
    assert_eq!(ask_disposition(true, S::Delivered), A::Connecting);
    assert_eq!(ask_disposition(true, S::HandledLocally), A::HandledLocally);
    assert_eq!(ask_disposition(false, S::Delivered), A::Sent);
    assert_eq!(ask_disposition(false, S::Queued), A::Queued);
    assert_eq!(ask_disposition(false, S::HandledLocally), A::HandledLocally);
}

/// An `interrupted` written before the cause existed, or by a caller that
/// leaves it out, still reads as a person's stop; the auto-stop's shape is
/// what the MCP tool description tells the model to look for.
#[test]
fn an_interrupted_answer_names_its_cause_on_the_wire() {
    let legacy: PaneAnswer =
        serde_json::from_str(r#"{"state":"interrupted"}"#).expect("legacy shape reads");
    assert_eq!(
        legacy,
        PaneAnswer::Interrupted {
            cause: InterruptCause::User
        }
    );
    let json = serde_json::to_value(PaneAnswer::Interrupted {
        cause: InterruptCause::ExtraUsage {
            resets_at: Some(1_791_340_200),
        },
    })
    .expect("serialize");
    assert_eq!(
        json,
        serde_json::json!({
            "state": "interrupted",
            "cause": { "by": "extra_usage", "resets_at": 1_791_340_200 }
        })
    );
}
