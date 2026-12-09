//! Where a conversation's boundaries are: where a response ends, which
//! consecutive tool calls form one run, which row owns a nested call, and
//! whether anything in a range is still going.
//!
//! One home for every such rule, so the row walk, the fold decision, and the
//! click handler cannot answer the same question differently — they did, and a
//! group held itself open on a call that belonged to an inner card.
//!
//! Split by what each question needs rather than gathered under one type: a
//! response boundary reads `items` alone, while a tool run has to know which
//! calls are nested. [`TranscriptStructure`] carries the nesting-aware half and
//! *borrows* a hierarchy the caller already built — building one per query puts
//! a map allocation behind every response bar on the paint path, which the row
//! walk's linearity guard rejects.

use std::collections::HashSet;
use std::ops::Range;

use daruda_acp::ChatItem;

use super::rows::is_bodyless;
use super::tool_hierarchy::ToolHierarchy;

/// The agent run starting at `start`: every item up to (not including) the next
/// user message or the stop marker that cut it, whichever comes first, else the
/// end of the conversation.
///
/// A marker closes the run it cut so the response bar summarizes what actually
/// ran and the marker stays a top-level row instead of folding away with the
/// response. An empty range when `start` is past the end, so a prompt with no
/// reply yet is not a special case.
pub(super) fn response_run(items: &[ChatItem], start: usize) -> Range<usize> {
    let end = items
        .iter()
        .skip(start)
        .position(|item| {
            matches!(
                item,
                ChatItem::UserText(_) | ChatItem::Interrupted | ChatItem::Handoff(_)
            )
        })
        .map_or(items.len(), |offset| start + offset);
    start.min(end)..end
}

/// Whether an item is still being produced, by its own status alone.
pub(super) fn is_active(item: &ChatItem) -> bool {
    match item {
        ChatItem::AssistantText { streaming, .. } | ChatItem::Thinking { streaming, .. } => {
            *streaming
        }
        ChatItem::ToolCall(tc) => tc.status.is_live(),
        ChatItem::UserText(_)
        | ChatItem::Permission(_)
        | ChatItem::Failure(_)
        | ChatItem::Compaction(_)
        | ChatItem::Interrupted
        | ChatItem::Handoff(_) => false,
    }
}

/// Whether anything in `run` is active. Out-of-range indices read inactive
/// rather than panicking, so a stale key resolves to "settled".
pub(super) fn run_active(items: &[ChatItem], run: Range<usize>) -> bool {
    items.get(run).is_some_and(|run| run.iter().any(is_active))
}

/// The nesting-aware boundary questions, over a hierarchy the caller owns.
///
/// Two shared borrows, so it is `Copy`: a query can hand its own value to an
/// iterator it returns without tying that iterator to a temporary.
#[derive(Clone, Copy)]
pub(super) struct TranscriptStructure<'a> {
    items: &'a [ChatItem],
    hierarchy: &'a ToolHierarchy<'a>,
    /// Top-level calls that are rows of their own and end any run they meet
    /// (questions). View state rather than anything an item carries, so the
    /// caller hands it in; without it every top-level call can join a run.
    standalone: Option<&'a HashSet<String>>,
}

impl<'a> TranscriptStructure<'a> {
    pub(super) fn new(items: &'a [ChatItem], hierarchy: &'a ToolHierarchy<'a>) -> Self {
        Self {
            items,
            hierarchy,
            standalone: None,
        }
    }

    /// The same structure with `ids` standing apart from tool runs.
    pub(super) fn with_standalone(self, ids: &'a HashSet<String>) -> Self {
        Self {
            standalone: Some(ids),
            ..self
        }
    }

    /// Whether the item at `ix` is a top-level call that is a row of its own
    /// instead of a tool run's member.
    pub(super) fn stands_alone(&self, ix: usize) -> bool {
        matches!(
            (self.items.get(ix), self.standalone),
            (Some(ChatItem::ToolCall(tc)), Some(ids))
                if !self.hierarchy.is_nested_child(tc) && ids.contains(&tc.id)
        )
    }

    /// Whether the item at `ix` is a top-level call a tool run holds.
    pub(super) fn grouped_tool(&self, ix: usize) -> bool {
        self.top_level_tool(ix) && !self.stands_alone(ix)
    }

    /// Whether the item at `ix` is a tool call that earns a row of its own.
    pub(super) fn top_level_tool(&self, ix: usize) -> bool {
        matches!(self.items.get(ix), Some(ChatItem::ToolCall(tc)) if !self.hierarchy.is_nested_child(tc))
    }

    /// Whether the item at `ix` earns a row of its own at all. A nested child
    /// renders inside its parent's card and an empty streaming chunk renders
    /// nothing, so the row walk passes over both.
    pub(super) fn owns_a_row(&self, ix: usize) -> bool {
        match self.items.get(ix) {
            Some(ChatItem::ToolCall(tc)) => !self.hierarchy.is_nested_child(tc),
            Some(item) => !is_bodyless(item),
            None => false,
        }
    }

    /// Whether the item at `ix` is a thought with something in it — the one
    /// non-call item a tool run carries as a member.
    pub(super) fn is_thought(&self, ix: usize) -> bool {
        matches!(self.items.get(ix), Some(item @ ChatItem::Thinking { .. }) if !is_bodyless(item))
    }

    /// The stretch of top-level tool calls beginning at `start`, bounded by
    /// `limit`, ending at the first row-owning item that is neither a call nor a
    /// thought — agents narrate before nearly every call — or at a standalone
    /// call. A passed-over item is spanned, not a boundary, and the filter is
    /// never read, so it cannot split a run. Ask [`Self::group_members`] for
    /// what the group holds.
    pub(super) fn tool_run(&self, start: usize, limit: usize) -> Range<usize> {
        let mut k = start + 1;
        while k < limit && (!self.owns_a_row(k) || self.grouped_tool(k) || self.is_thought(k)) {
            k += 1;
        }
        start..k
    }

    /// The calls a run's group holds, without the thoughts between them.
    pub(super) fn group_calls(self, run: Range<usize>) -> impl Iterator<Item = usize> + Clone + 'a {
        run.filter(move |&ix| self.grouped_tool(ix))
    }

    /// The thoughts a run's group holds, without its calls.
    pub(super) fn group_thoughts(
        self,
        run: Range<usize>,
    ) -> impl Iterator<Item = usize> + Clone + 'a {
        run.filter(move |&ix| self.is_thought(ix))
    }

    /// Every item that renders as one of the group's children, in transcript
    /// order — by [`Self::tool_run`]'s boundary, its calls and its thoughts.
    pub(super) fn group_members(
        self,
        run: Range<usize>,
    ) -> impl Iterator<Item = usize> + Clone + 'a {
        run.filter(move |&ix| self.owns_a_row(ix))
    }

    /// Whether a run's group is still being produced — what its fold rule
    /// reads. Members' own status only, no subtree: a nested child belongs to
    /// an inner card, and a live call already escapes the group's fold.
    pub(super) fn group_active(self, run: Range<usize>) -> bool {
        self.group_members(run).any(|ix| is_active(&self.items[ix]))
    }

    /// How many separate top-level tool runs `run` holds. One run means the
    /// group bar below carries the whole tally, which is what the turn bar
    /// checks before deciding whether repeating it would say anything.
    pub(super) fn top_level_tool_runs(&self, run: Range<usize>) -> usize {
        let limit = run.end;
        let mut runs = 0;
        let mut k = run.start;
        while k < limit {
            if self.grouped_tool(k) {
                runs += 1;
                k = self.tool_run(k, limit).end;
            } else {
                k += 1;
            }
        }
        runs
    }

    /// The `items` index of the call that owns a row for `id` — itself when its
    /// parent is absent from `items`, else the nearest present ancestor.
    pub(super) fn owning_item(&self, id: &str) -> Option<usize> {
        self.hierarchy.owning_row_index(id)
    }
}

#[cfg(test)]
mod tests;
