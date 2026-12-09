//! How an attempt failed, and the output contract whose breach becomes
//! one of those failures.

use std::path::PathBuf;
use std::time::Duration;

/// Why one attempt at a node did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeFailure {
    Timeout {
        elapsed: Duration,
    },
    /// The turn ended normally but the node wrote no usable output.
    NoOutput {
        expected: PathBuf,
    },
    /// Something other than a plain file is standing where the output
    /// belongs — a link, most often, whose target's size would otherwise
    /// pass for work this node did.
    OutputNotAFile {
        expected: PathBuf,
    },
    /// The output path does not stay inside the run directory: a link on
    /// the way to it, or on it, points somewhere else.
    OutputEscapes {
        expected: PathBuf,
        resolved: PathBuf,
    },
    /// The output is a plain file this node wrote, and its contents are not
    /// the shape the node declared.
    ///
    /// One `problem` and a count, not the list: this reaches `run.md`, the
    /// run log's record and a repair's `{{failure}}`, all of which want a
    /// line. The whole list goes to the correction prompt, which is the only
    /// reader that can act on it.
    OutputSchema {
        expected: PathBuf,
        problem: String,
        more: usize,
    },
    /// `stop_reason` was `MaxTokens` — the output may be truncated.
    ContextExhausted,
    /// `stop_reason` was `MaxTurnRequests`.
    TurnLimit,
    /// `stop_reason` was `Refusal`. Re-asking the same thing gets refused
    /// again, so this never retries.
    Refused,
    TurnFailed(String),
    SessionError(String),
    /// A mode, model or effort the adapter did not advertise, or requested
    /// and not applied.
    UnsupportedSetting {
        field: &'static str,
        value: String,
        available: Vec<String>,
    },
    PermissionDenied {
        tool: String,
    },
    /// A model / effort the adapter advertised and then refused to set.
    /// Distinct from [`NodeFailure::UnsupportedSetting`]: that one is what
    /// the adapter never offered, this one is what it offered and then
    /// declined, which is the adapter's own inconsistency and worth saying
    /// separately in `run.md`.
    SettingRejected {
        config_id: String,
        reason: String,
    },
    Exit {
        code: Option<i32>,
    },
    /// The process running the attempt died with its attempts spent. Kept
    /// to read logs of builds that counted such an attempt; a crash spends
    /// no attempt now, so the engine no longer ends a node this way.
    Interrupted,
    /// A failure an older build journaled: only its rendered text survived,
    /// so it is reported as written rather than guessed back into a kind.
    Recorded(String),
}

impl NodeFailure {
    /// The failures a retry cannot change, because nothing a second
    /// attempt does is different.
    ///
    /// A refusal is the obvious one: re-asking the same thing gets refused
    /// again. `UnsupportedSetting` is the quieter one — it compares the
    /// node's pinned `model` / `effort` / `mode` against what the adapter
    /// advertises, and neither side moves within a run. It also fails
    /// *before* the prompt is sent, so every further attempt reaches the
    /// same point and stops there: a node with `max_attempts: 5` opens five
    /// sessions and sits through four waits to be told the same thing.
    ///
    /// `PermissionDenied` deliberately stays retryable. The policy is fixed
    /// for the run, but whether the agent reaches for that tool at all is
    /// not — a second attempt may simply not ask.
    pub fn forbids_retry(&self) -> bool {
        matches!(
            self,
            NodeFailure::Refused
                | NodeFailure::UnsupportedSetting { .. }
                | NodeFailure::SettingRejected { .. }
        )
    }
}

impl std::fmt::Display for NodeFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NodeFailure::Timeout { elapsed } => {
                write!(f, "timed out after {} seconds", elapsed.as_secs())
            }
            NodeFailure::NoOutput { expected } => {
                write!(f, "no output written to {}", expected.display())
            }
            NodeFailure::OutputNotAFile { expected } => {
                write!(f, "{} is not a plain file", expected.display())
            }
            NodeFailure::OutputEscapes { expected, resolved } => write!(
                f,
                "the output {} resolves through a link, to {}",
                expected.display(),
                resolved.display()
            ),
            NodeFailure::OutputSchema {
                expected,
                problem,
                more: 0,
            } => write!(
                f,
                "{} does not match its output schema: {problem}",
                expected.display()
            ),
            NodeFailure::OutputSchema {
                expected,
                problem,
                more,
            } => write!(
                f,
                "{} does not match its output schema: {problem} (and {more} more)",
                expected.display()
            ),
            NodeFailure::ContextExhausted => {
                write!(f, "the context window ran out; the output may be truncated")
            }
            NodeFailure::TurnLimit => write!(f, "the turn-request limit was reached"),
            NodeFailure::Refused => write!(f, "the agent refused the request"),
            NodeFailure::TurnFailed(msg) => write!(f, "the turn failed: {msg}"),
            NodeFailure::SessionError(msg) => write!(f, "the session failed: {msg}"),
            NodeFailure::UnsupportedSetting {
                field,
                value,
                available,
            } => write!(
                f,
                "the agent does not offer {field} `{value}` (it offers {available:?})"
            ),
            NodeFailure::PermissionDenied { tool } => {
                write!(f, "permission was refused for `{tool}`")
            }
            NodeFailure::SettingRejected { config_id, reason } => write!(
                f,
                "the agent offered `{config_id}` and then refused to set it: {reason}"
            ),
            NodeFailure::Exit { code: Some(c) } => write!(f, "exited with status {c}"),
            NodeFailure::Exit { code: None } => write!(f, "was killed by a signal"),
            NodeFailure::Interrupted => {
                write!(
                    f,
                    "was interrupted when the app stopped, and has no attempts left"
                )
            }
            NodeFailure::Recorded(text) => f.write_str(text),
        }
    }
}

/// Whether what a node wrote is what it owed.
///
/// A trait so the rule has one implementation and two moments to be asked
/// at: the scheduler asks after the runner has returned, and a correction
/// turn has to ask while the session it would speak into is still open.
pub trait OutputContract {
    fn check(&self) -> Result<(), ContractBreach>;
}

/// Every reason one output did not meet its contract.
///
/// Separate from [`NodeFailure`] because the two are read by different
/// readers. A `NodeFailure`'s `Display` is deliberately one terse line —
/// it is rendered into `run.md`, the run log, and a repair
/// prompt's `{{failure}}` — while an agent being asked to correct what it
/// wrote needs every reason it was wrong, not the first one.
///
/// `first` plus `rest` rather than a `Vec`: an `Err` carrying no reason is
/// then unrepresentable, and there is always a line to lead with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractBreach {
    pub kind: BreachKind,
    /// Always at least one line.
    pub first: String,
    pub rest: Vec<String>,
}

/// Which way the contract was not met. Each variant carries what its
/// failure line names, so a breach cannot be built without the paths the
/// [`NodeFailure`] it becomes needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BreachKind {
    /// Nothing on the path, or a file with nothing in it — the same thing
    /// to whoever reads it next.
    Missing {
        expected: PathBuf,
    },
    NotAFile {
        expected: PathBuf,
    },
    Escapes {
        expected: PathBuf,
        resolved: PathBuf,
    },
    /// The file is this node's and its contents are not the declared shape.
    /// The problems themselves are the breach's lines — this carries only what
    /// the failure line names.
    Schema {
        expected: PathBuf,
    },
    /// The output is this node's, well-formed, and does not say the work is
    /// over — the node declared `continue_until` and the field it named says
    /// otherwise.
    ///
    /// A breach rather than a verdict of its own because everything that
    /// follows one is what this needs too: another turn on the open session,
    /// a line in the record, a failure if the turns run out.
    Unfinished {
        expected: PathBuf,
    },
}

/// The one place a breach becomes the failure a run reports, so the two
/// vocabularies cannot drift into disagreeing about the same file.
impl From<ContractBreach> for NodeFailure {
    fn from(breach: ContractBreach) -> Self {
        let ContractBreach { kind, first, rest } = breach;
        match kind {
            BreachKind::Missing { expected } => NodeFailure::NoOutput { expected },
            BreachKind::NotAFile { expected } => NodeFailure::OutputNotAFile { expected },
            BreachKind::Escapes { expected, resolved } => {
                NodeFailure::OutputEscapes { expected, resolved }
            }
            BreachKind::Schema { expected } => NodeFailure::OutputSchema {
                expected,
                problem: first,
                more: rest.len(),
            },
            // Reported as the schema failure it is a cousin of: the file is
            // there and its contents are not what the node was asked for.
            // Distinguishing the two in the *failure* would split a vocabulary
            // whose only reader is a person, and `first` already says which.
            BreachKind::Unfinished { expected } => NodeFailure::OutputSchema {
                expected,
                problem: first,
                more: rest.len(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The run's own line has to name the same file the breach was about,
    /// or the two vocabularies are describing different outputs.
    #[test]
    fn a_breach_becomes_the_failure_that_names_the_same_file() {
        let expected = PathBuf::from("/run/design.md");
        let breach = ContractBreach {
            kind: BreachKind::Missing {
                expected: expected.clone(),
            },
            first: "nothing usable is at /run/design.md".to_string(),
            rest: vec!["it needs a `## Risks` section".to_string()],
        };

        assert_eq!(
            NodeFailure::from(breach),
            NodeFailure::NoOutput { expected }
        );
    }

    #[test]
    fn failure_display_is_prompt_facing_and_names_the_cause() {
        let timeout = NodeFailure::Timeout {
            elapsed: Duration::from_secs(600),
        };
        let text = timeout.to_string();
        assert!(
            text.contains("600"),
            "the elapsed time belongs in the text: {text}"
        );

        let refused = NodeFailure::Refused;
        assert!(!refused.to_string().is_empty());

        let exit = NodeFailure::Exit { code: Some(101) };
        assert!(exit.to_string().contains("101"));
    }

    /// The line is "would a second attempt reach a different point", not
    /// "was this the agent's fault". A pinned setting the adapter does not
    /// offer fails before the prompt every time; a denied tool may simply
    /// not be reached for on the next attempt.
    #[test]
    fn a_retry_is_refused_only_where_it_could_not_change_anything() {
        assert!(NodeFailure::Refused.forbids_retry());
        assert!(
            NodeFailure::UnsupportedSetting {
                field: "model",
                value: "opus".to_string(),
                available: vec!["sonnet".to_string()],
            }
            .forbids_retry()
        );

        assert!(
            !NodeFailure::PermissionDenied {
                tool: "write".to_string()
            }
            .forbids_retry()
        );
        assert!(
            !NodeFailure::Timeout {
                elapsed: Duration::ZERO
            }
            .forbids_retry()
        );
        assert!(!NodeFailure::Exit { code: Some(1) }.forbids_retry());
    }
}
