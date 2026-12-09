use super::*;

/// A person distinguishes these at a glance, so no two may share a glyph
/// or a colour — and an error outranks whatever the activity says.
#[gpui::test]
fn chip_states_have_distinct_signals_and_errors_take_precedence(cx: &mut gpui::TestAppContext) {
    crate::test_support::init_gpui_component(cx);
    let connected = AgentSessionStatus::Connected;
    let cases = [
        (ActivityState::Idle, OrchestratorChipState::Idle),
        (ActivityState::Working, OrchestratorChipState::Working),
        (
            ActivityState::AwaitingPermission,
            OrchestratorChipState::AwaitingPermission,
        ),
    ];
    let error = AgentSessionStatus::Error {
        message: "test failure".into(),
        remedy: daruda_acp::Remedy::Retry,
    };
    cx.update(|cx| {
        let mut glyphs = std::collections::HashSet::new();
        let mut colors = Vec::new();
        for (activity, expected) in cases {
            assert_eq!(
                OrchestratorChipState::from_activity(activity, &connected),
                expected
            );
            let (glyph, color, tooltip) = expected.appearance(cx);
            assert!(glyphs.insert(glyph), "{expected:?} reuses a glyph");
            assert!(!tooltip.is_empty(), "{expected:?} has no tooltip");
            colors.push((expected, color));
        }
        // A question is the permission's "needs you" signal in other
        // words: same glyph and colour, its own tooltip.
        assert_eq!(
            OrchestratorChipState::from_activity(ActivityState::AwaitingAnswer, &connected),
            OrchestratorChipState::AwaitingAnswer
        );
        let (answer_glyph, answer_color, answer_tooltip) =
            OrchestratorChipState::AwaitingAnswer.appearance(cx);
        let (permission_glyph, permission_color, permission_tooltip) =
            OrchestratorChipState::AwaitingPermission.appearance(cx);
        assert_eq!(
            (answer_glyph, answer_color),
            (permission_glyph, permission_color)
        );
        assert_ne!(answer_tooltip, permission_tooltip);
        assert_eq!(
            OrchestratorChipState::from_activity(ActivityState::Working, &error),
            OrchestratorChipState::Failed,
            "an error outranks the activity"
        );
        for extra in [
            OrchestratorChipState::Failed,
            OrchestratorChipState::NotStarted,
        ] {
            let (glyph, color, tooltip) = extra.appearance(cx);
            assert!(glyphs.insert(glyph), "{extra:?} reuses a glyph");
            assert!(!tooltip.is_empty(), "{extra:?} has no tooltip");
            colors.push((extra, color));
        }
        for (i, (state, color)) in colors.iter().enumerate() {
            for (other, other_color) in &colors[i + 1..] {
                assert_ne!(
                    color, other_color,
                    "{state:?} and {other:?} are the same colour"
                );
            }
        }
    });
}
