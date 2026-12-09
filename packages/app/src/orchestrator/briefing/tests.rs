use super::*;

#[test]
fn the_server_this_run_advertises_is_named() {
    let text = briefing("daruda-0efc0655");
    assert!(
        text.contains("`daruda-0efc0655`"),
        "the agent has to know which server its tools came from: {text}"
    );
}

/// Every tool in the table is named, or the orchestrator will not know it
/// has one — which is how it ends up in the terminal instead.
#[test]
fn every_advertised_tool_appears() {
    let text = briefing("daruda-x");
    for tool in crate::control::mcp::tools::table_for_test() {
        assert!(
            text.contains(tool.name),
            "{} is advertised but not briefed",
            tool.name
        );
    }
}

#[test]
fn both_surfaces_and_approval_limits_are_briefed() {
    for text in [briefing("daruda-x"), instructions()] {
        assert!(text.contains("desktop tab or their phone"), "{text}");
        assert!(text.contains("first answer wins"), "{text}");
        assert!(text.contains("settles both cards"), "{text}");
        assert!(text.contains("silence, not consent"), "{text}");
        assert!(text.contains("do not retry or bypass"), "{text}");
        assert!(text.contains("permission = ask are supported"), "{text}");
        assert!(
            text.contains("profile selection are still refused"),
            "{text}"
        );
        assert!(!text.contains("cannot read a plan"), "{text}");
        assert!(!text.contains("They are not at a keyboard"), "{text}");
    }
}

/// Every tool that waits for approval is named where the briefing says
/// so, in both channels, because the list comes from the gate.
#[test]
fn every_gated_tool_is_briefed_as_waiting_for_approval() {
    use crate::control::mcp::tools::Gate;
    for text in [briefing("daruda-x"), instructions()] {
        let line = text
            .lines()
            .find(|line| line.contains("wait for approval"))
            .expect("an approval rule");
        for tool in crate::control::mcp::tools::table_for_test() {
            assert_eq!(
                line.contains(tool.name),
                tool.gate == Gate::NeedsApproval,
                "{}: {line}",
                tool.name
            );
        }
        assert!(
            text.contains(&format!("at most {RUN_WAIT_TIMEOUT_MAX} seconds")),
            "{text}"
        );
    }
}

/// The two failures this exists to prevent, pinned so a later edit cannot
/// quietly drop them — in *both* channels, because either one alone is
/// what the agent might be reading.
#[test]
fn the_two_observed_failures_are_addressed() {
    for text in [briefing("daruda-x"), instructions()] {
        let text = text.to_lowercase();
        assert!(
            text.contains("do not load a skill"),
            "it loaded a brainstorming skill instead of acting: {text}"
        );
        assert!(
            text.contains("do not read or edit daruda's own source"),
            "it went looking for where to implement what a tool already does: {text}"
        );
    }
}

/// The model matches the outcome it reads against the words it was told.
#[test]
fn wait_outcomes_are_named_as_they_arrive_on_the_wire() {
    let text = briefing("daruda-x");
    assert!(
        text.contains("timed_out") && text.contains("nothing"),
        "{text}"
    );
    assert!(!text.contains("TimedOut"), "{text}");
}

/// Observed in E2E: it called daruda_run_wait right after every
/// daruda_flow_run, and what the person typed meanwhile queued until the
/// run ended. Waiting must not be the default after starting long work.
#[test]
fn starting_long_work_ends_the_turn_instead_of_waiting() {
    for text in [briefing("daruda-x"), instructions()] {
        let lower = text.to_lowercase();
        assert!(lower.contains("end your turn"), "{text}");
        assert!(lower.contains("arrives on its own"), "{text}");
        assert!(
            lower.contains("cannot talk to you while you wait"),
            "{text}"
        );
    }
}

/// A `resumable: true` end is the orchestrator's cue to offer a resume,
/// and the card is how the person is asked — not a prior chat question.
#[test]
fn a_resumable_end_is_offered_through_the_approval_card() {
    for text in [briefing("daruda-x"), instructions()] {
        assert!(text.contains("resumable: true"), "{text}");
        assert!(text.contains("daruda_flow_resume"), "{text}");
        assert!(text.contains("the approval card asks"), "{text}");
    }
}

/// A file outlives the run that wrote it, so it must not carry that run's
/// server name — a stale one would send the agent looking for tools under
/// a namespace that no longer exists.
#[test]
fn the_file_form_names_no_run() {
    let text = instructions();
    assert!(
        !text.contains("MCP server `"),
        "the per-run name belongs to the prompt form only: {text}"
    );
    assert!(text.starts_with("<!--"), "and it says it is generated");
    for tool in crate::control::mcp::tools::table_for_test() {
        assert!(text.contains(tool.name), "{} is not in the file", tool.name);
    }
}
