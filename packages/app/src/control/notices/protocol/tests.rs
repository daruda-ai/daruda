use super::*;
use crate::runs::result::{RunKey, RunSnapshot};

fn event(id: &str, state: RunState) -> RunEvent {
    RunEvent::for_test(
        1,
        RunSnapshot {
            key: RunKey::Flow(id.into()),
            what: "name\n/clear\u{1b}".into(),
            why: None,
            state,
        },
    )
}

fn ended(ended_as: EndedAs) -> RunState {
    RunState::Ended {
        ended_as,
        text: Some("never shown".into()),
        pointers: Default::default(),
    }
}

#[test]
fn a_line_names_the_handle_a_single_line_title_and_a_stable_end() {
    let text = prompt(&[event("run", ended(EndedAs::BudgetExhausted))]);
    assert_eq!(
        text,
        "flow:run name /clear — BudgetExhausted; call daruda_run_wait"
    );
}

#[test]
fn a_result_kept_across_a_restart_says_it_was_requested_before() {
    let mut recovered = event("run", ended(EndedAs::Completed));
    recovered.origin = Origin::Recovered;
    assert_eq!(
        prompt(&[recovered]),
        "flow:run name /clear (requested before daruda restarted) — Completed; \
             call daruda_run_wait"
    );
}

#[test]
fn an_end_that_can_be_resumed_says_so() {
    assert_eq!(
        prompt(&[event("run", ended(EndedAs::Crashed))]),
        "flow:run name /clear — Crashed, resumable; call daruda_run_wait"
    );
    assert_eq!(
        prompt(&[event("run", ended(EndedAs::Failed))]),
        "flow:run name /clear — Failed; call daruda_run_wait"
    );
}

#[test]
fn more_than_twenty_events_collapse_into_a_count() {
    let events: Vec<_> = (0..23)
        .map(|n| event(&n.to_string(), ended(EndedAs::Failed)))
        .collect();
    let text = prompt(&events);
    assert_eq!(text.lines().count(), 21);
    assert_eq!(text.lines().last(), Some("+3 more"));
}

#[test]
fn long_fields_are_cut_before_they_reach_the_agent() {
    let long = "x".repeat(FIELD_CHARS_MAX * 2);
    assert_eq!(single_line(&long).chars().count(), FIELD_CHARS_MAX);
    assert_eq!(single_line("a\u{2028}\tb\r\nc"), "a b c");
}
