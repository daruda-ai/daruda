//! The phone's side of one agent turn.
//!
//! Two relays report a turn to the phone — its first response and its
//! completion — and they have to agree about what the sender already has, or a
//! turn whose opening message is also its closing one goes out twice. This is
//! where they agree: one value, owned by `AgentChatView`, that outlives the
//! first response and remembers which message it carried.
//!
//! The state is sealed. [`PhoneTurn`](crate::phone_turn::PhoneTurn) is a
//! newtype over a private `State`, so every transition goes through a method
//! here and no caller can put a turn into a shape the relays would misread.
//! GPUI-free: it reads `ChatItem`s and answers questions, and the phone
//! relay renders and sends.

use daruda_acp::ChatItem;

/// Which responses this phone-solicited turn owes its sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneTurnMode {
    FirstResponse,
    CompletionOnly,
}

/// What a chat item appended since a [`PhoneTurn`] was armed resolves to, if
/// anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstResponseOutcome {
    /// The agent's first visible reply was text.
    ///
    /// `message_id` names the assistant message it came from, when the agent
    /// supplied one. It travels with the text because it identifies *that*
    /// message: the completion relay reports the turn's last message, and
    /// whether the sender already has it is a question about which message,
    /// not about whether two previews happen to render the same.
    Text {
        text: String,
        message_id: Option<String>,
    },
    /// The agent went straight to a tool call with no preceding text.
    /// `tool_title` names it when the agent supplied a non-empty title.
    Tool { tool_title: Option<String> },
}

impl FirstResponseOutcome {
    /// The assistant message this outcome put on the phone, when it named one.
    /// A tool ack carries no agent text, so it names nothing and the
    /// completion still owes the sender an answer.
    fn message_id(&self) -> Option<String> {
        match self {
            Self::Text { message_id, .. } => message_id.clone(),
            Self::Tool { .. } => None,
        }
    }
}

/// Private shape behind [`PhoneTurn`] — see the module docs for why it is not
/// reachable from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    CompletionOnly {
        items_len_at_start: usize,
    },
    /// Nothing has gone out yet. `items_len_at_start` is where in `items` to
    /// resume scanning (the length when this turn's prompt was echoed, so the
    /// echoed `UserText` is never mistaken for a response); `started_at`
    /// drives the fallback pump's overdue check.
    Waiting {
        started_at: std::time::Instant,
        items_len_at_start: usize,
    },
    /// A report has gone out. `message_id` names the assistant message it
    /// carried, when the agent named one; `None` covers a tool ack, the fixed
    /// fallback ack, and an agent that omits ids — none of which put the
    /// turn's answer on the phone, so the completion still owes one.
    ///
    /// `items_len_at_start` is carried through unchanged: the completion
    /// relay still needs to know where this turn's own output begins.
    Answered {
        message_id: Option<String>,
        items_len_at_start: usize,
    },
}

/// The phone's side of one turn: what the sender is owed, and what they have
/// already been given.
///
/// Owned by `AgentChatView` as `Option<PhoneTurn>`; `None` means the in-flight
/// turn did not come from the phone, so nothing here applies.
///
/// # Known limitation
///
/// `answer` records that a report was *composed*, not that the phone
/// received it. A report can still be dropped downstream by the bridge gate
/// (feature off, nobody paired). That gate is shared with the completion
/// relay, so a closed gate drops both and the sender sees no difference; only
/// disabling the phone channels mid-turn and re-enabling it before the turn ends can
/// lose an answer. Recording on delivery instead would split the decision and
/// the transition across two calls, and a caller that took the first without
/// the second would re-ack on every pump tick — a likelier failure than the
/// one it prevents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneTurn(State);

impl PhoneTurn {
    /// Arm a turn anchored at `now`, scanning `items` from `items_len` onward.
    pub(crate) fn start(now: std::time::Instant, items_len: usize) -> Self {
        Self::with_mode(PhoneTurnMode::FirstResponse, now, items_len)
    }

    pub(crate) fn with_mode(
        mode: PhoneTurnMode,
        now: std::time::Instant,
        items_len: usize,
    ) -> Self {
        Self(match mode {
            PhoneTurnMode::FirstResponse => State::Waiting {
                started_at: now,
                items_len_at_start: items_len,
            },
            PhoneTurnMode::CompletionOnly => State::CompletionOnly {
                items_len_at_start: items_len,
            },
        })
    }

    /// Whether the sender is still waiting for the first sign of life.
    pub(crate) fn is_waiting(&self) -> bool {
        matches!(self.0, State::Waiting { .. })
    }

    /// Whether `timeout_secs` has elapsed with nothing qualifying found yet —
    /// the periodic fallback pump's readiness check. A turn already answered
    /// is never overdue.
    pub(crate) fn is_overdue(&self, now: std::time::Instant, timeout_secs: u64) -> bool {
        match &self.0 {
            State::Waiting { started_at, .. } => {
                now.saturating_duration_since(*started_at).as_secs() >= timeout_secs
            }
            State::Answered { .. } | State::CompletionOnly { .. } => false,
        }
    }

    /// The first item appended since this turn was armed that resolves it, if
    /// any — `None` means keep waiting, and a turn already answered resolves
    /// nothing further.
    ///
    /// A still-streaming `AssistantText` and any `Thinking` item are skipped:
    /// reasoning isn't the visible reply, and a text reply must be complete
    /// before it's worth sending (see `daruda_acp::ChatItem::AssistantText`'s
    /// `streaming` field). A settled message with no text is skipped too —
    /// `daruda_acp` collapses a content block it cannot render to an empty
    /// string, and an empty notification is worse than a late one.
    ///
    /// Private: resolving without recording is what lets the same response go
    /// out again on every later event, so [`Self::take_first_response`] is the
    /// only way to reach it.
    fn first_response(&self, items: &[ChatItem]) -> Option<FirstResponseOutcome> {
        let State::Waiting {
            items_len_at_start, ..
        } = &self.0
        else {
            return None;
        };
        items
            .get(*items_len_at_start..)?
            .iter()
            .find_map(|item| match item {
                ChatItem::AssistantText {
                    text,
                    streaming: false,
                    message_id,
                    ..
                } if !text.trim().is_empty() => Some(FirstResponseOutcome::Text {
                    text: text.clone(),
                    message_id: message_id.clone(),
                }),
                ChatItem::ToolCall(tool) => Some(FirstResponseOutcome::Tool {
                    tool_title: Some(tool.title.clone()).filter(|t| !t.is_empty()),
                }),
                _ => None,
            })
    }

    /// Record that a report went out, naming the assistant message it carried
    /// if any. The one transition into `Answered`, so a turn cannot be marked
    /// answered field-wise from several call paths.
    ///
    /// Returns whether this call is the one that answered a waiting turn, so
    /// the caller emits its ack exactly once. Already-answered turns return
    /// `false` and keep the message they first reported: the completion asks
    /// about *that* message, and letting a later ack overwrite it would hand
    /// the sender a report they already have.
    #[must_use = "the caller emits its ack only when this call is the one that answered"]
    pub(crate) fn answer(&mut self, message_id: Option<String>) -> bool {
        let State::Waiting {
            items_len_at_start, ..
        } = self.0
        else {
            return false;
        };
        self.0 = State::Answered {
            message_id,
            items_len_at_start,
        };
        true
    }

    /// Resolve this turn's first response and record it as sent, in one step.
    ///
    /// The relay's only entry point. Resolving is a query and recording is a
    /// transition, and a caller able to take the first without the second
    /// would re-send the same response on every later event — so they are not
    /// separable here. [`Self::answer`] stays the single write into
    /// `Answered`; a `false` from it means the turn was not waiting after all,
    /// and nothing is reported.
    pub(crate) fn take_first_response(
        &mut self,
        items: &[ChatItem],
    ) -> Option<FirstResponseOutcome> {
        let outcome = self.first_response(items)?;
        self.answer(outcome.message_id()).then_some(outcome)
    }

    /// Where this turn's own output begins in `items`.
    ///
    /// The completion relay bounds its scan to it, so a turn that produced no
    /// text of its own reports exactly that instead of handing the sender an
    /// earlier turn's answer as if it were this one's.
    pub fn items_anchor(&self) -> usize {
        match &self.0 {
            State::CompletionOnly { items_len_at_start }
            | State::Waiting {
                items_len_at_start, ..
            }
            | State::Answered {
                items_len_at_start, ..
            } => *items_len_at_start,
        }
    }

    /// Whether the phone already has `message_id` — the completion relay's
    /// question, asked of the message it is about to report.
    ///
    /// An unnamed message never matches: without identity the honest answer is
    /// "cannot tell", and repeating an answer is the lesser failure against
    /// swallowing one.
    pub fn already_sent(&self, message_id: Option<&str>) -> bool {
        match (&self.0, message_id) {
            (
                State::Answered {
                    message_id: Some(sent),
                    ..
                },
                Some(reporting),
            ) => sent == reporting,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;
