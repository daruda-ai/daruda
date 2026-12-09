//! Agent-facing pointer protocol, separate from localized desktop labels.
use crate::runs::{
    result::{EndedAs, RunState, WaitingOn},
    watch::{Origin, RunEvent},
};

const LINES_MAX: usize = 20;
const FIELD_CHARS_MAX: usize = 200;
/// Fixed English like the rest of the line: the reader is the orchestrator agent.
const RECOVERED_NOTE: &str = " (requested before daruda restarted)";
const RESUMABLE_NOTE: &str = ", resumable";

fn single_line(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                ' '
            } else {
                c
            }
        })
        .take(FIELD_CHARS_MAX)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Agent-facing names; fixed here so a Rust rename cannot change the protocol.
fn ended_label(ended_as: EndedAs) -> &'static str {
    match ended_as {
        EndedAs::Completed => "Completed",
        EndedAs::Failed => "Failed",
        EndedAs::Canceled => "Canceled",
        EndedAs::Stalled => "Stalled",
        EndedAs::Crashed => "Crashed",
        EndedAs::Interrupted => "Interrupted",
        EndedAs::Undelivered => "Undelivered",
        EndedAs::Error => "Error",
        EndedAs::BudgetExhausted => "BudgetExhausted",
    }
}

pub(super) fn prompt(events: &[RunEvent]) -> String {
    let mut lines: Vec<_> = events
        .iter()
        .take(LINES_MAX)
        .map(|event| {
            let snapshot = &event.snapshot;
            let handle = crate::control::mcp::runs::run_handle(snapshot.key.clone());
            let summary = match &snapshot.state {
                RunState::Ended { ended_as, .. } => {
                    let resumable = if event.resumable() {
                        RESUMABLE_NOTE
                    } else {
                        ""
                    };
                    format!("{}{resumable}", ended_label(*ended_as))
                }
                RunState::Running {
                    waiting_on: Some(WaitingOn::Question { node }),
                    ..
                } => format!("Waiting for an answer at {}", single_line(node)),
                RunState::Running {
                    waiting_on: Some(WaitingOn::Permission { tool }),
                    ..
                } => tool.as_deref().map_or_else(
                    || "Waiting for permission".into(),
                    |tool| format!("Waiting for permission: {}", single_line(tool)),
                ),
                RunState::Running {
                    waiting_on: Some(WaitingOn::Answer { question }),
                    ..
                } => format!("Waiting for an answer: {}", single_line(question)),
                _ => "State changed".into(),
            };
            let recovered = match event.origin {
                Origin::Live => "",
                Origin::Recovered => RECOVERED_NOTE,
            };
            format!(
                "{handle} {}{recovered} — {summary}; call daruda_run_wait",
                single_line(&snapshot.what)
            )
        })
        .collect();
    if events.len() > LINES_MAX {
        lines.push(format!("+{} more", events.len() - LINES_MAX));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests;
