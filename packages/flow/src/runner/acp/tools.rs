//! What a turn's tool calls came to.
//!
//! Folded here rather than through `daruda_acp::apply_update`: that builds the
//! chat pane's item list, keeping every diff body and output block alive for
//! the turn, and this crate caps what it retains (see `transcript`) precisely
//! to avoid holding a file's contents twice. It also resolves the agent's own
//! tool name through the session's adapter, which a runner does not hold — so
//! the protocol's coarser `kind` is the name here.

use crate::runner::{ToolOutcome, ToolUse};
use daruda_acp::{SessionUpdate, ToolKindView, ToolStatusView};

/// One turn's calls, keyed by the id the protocol amends them under: a call is
/// reported once and then updated, and the last word is the one worth keeping.
#[derive(Default)]
pub(super) struct ToolTrace {
    /// Insertion-ordered, because reading a node's work backwards is not how
    /// anyone diagnoses it.
    calls: Vec<(String, ToolUse)>,
}

impl ToolTrace {
    pub(super) fn observe(&mut self, update: &SessionUpdate) {
        let (id, kind, status) = match update {
            SessionUpdate::ToolCall(call) => (
                call.tool_call_id.0.to_string(),
                Some(kind_name(&daruda_acp::kind_of(&call.kind))),
                Some(outcome_of(daruda_acp::status_of(&call.status))),
            ),
            SessionUpdate::ToolCallUpdate(update) => (
                update.tool_call_id.0.to_string(),
                // An update may revise the kind — the chat pane's own fold
                // reads it here too. Dropping it left a call named by whatever
                // the announcement guessed, or `other` when there was none.
                update
                    .fields
                    .kind
                    .as_ref()
                    .map(|k| kind_name(&daruda_acp::kind_of(k))),
                update
                    .fields
                    .status
                    .as_ref()
                    .map(|s| outcome_of(daruda_acp::status_of(s))),
            ),
            _ => return,
        };
        match self.calls.iter_mut().find(|(seen, _)| seen == &id) {
            Some((_, use_)) => {
                if let Some(kind) = kind {
                    use_.name = kind.to_string();
                }
                if let Some(status) = status {
                    use_.outcome = status;
                }
            }
            None => self.calls.push((
                id,
                ToolUse {
                    name: kind.unwrap_or("other").to_string(),
                    outcome: status.unwrap_or(ToolOutcome::Unsettled),
                },
            )),
        }
    }

    pub(super) fn finish(self) -> Vec<ToolUse> {
        self.calls.into_iter().map(|(_, use_)| use_).collect()
    }
}

/// The protocol's own statuses, narrowed to what a reader of `run.md` needs:
/// a call that never settled is its own fact, not a pass and not a failure.
fn outcome_of(status: ToolStatusView) -> ToolOutcome {
    match status {
        ToolStatusView::Completed => ToolOutcome::Ok,
        ToolStatusView::Failed => ToolOutcome::Failed,
        _ => ToolOutcome::Unsettled,
    }
}

fn kind_name(kind: &ToolKindView) -> &'static str {
    match kind {
        ToolKindView::Read => "read",
        ToolKindView::Edit => "edit",
        ToolKindView::Delete => "delete",
        ToolKindView::Move => "move",
        ToolKindView::Search => "search",
        ToolKindView::Execute => "execute",
        ToolKindView::Think => "think",
        ToolKindView::Fetch => "fetch",
        ToolKindView::SwitchMode => "switch-mode",
        ToolKindView::Other => "other",
    }
}

#[cfg(test)]
mod tests;
