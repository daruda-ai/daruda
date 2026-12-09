//! Parent/child structure of a conversation's tool calls, built in one pass.
//!
//! Every rule about that structure lives here — a `parent_tool_id` naming a
//! call absent from `items` leaves the child top-level, an ancestor walk is
//! bounded so a malformed or cyclic link terminates, and a walk downward stops
//! at the depth the card stops rendering at. Callers ask questions; none of
//! them restate the rules.

use std::collections::HashMap;

use daruda_acp::{ChatItem, ToolCallItem};

/// Bounds malformed or cyclic subagent parent links.
pub(super) const SUBAGENT_NEST_DEPTH_CAP: usize = 8;

pub(super) struct ToolHierarchy<'a> {
    /// Tool-call id → its index in `items`. First occurrence wins.
    index_of: HashMap<&'a str, usize>,
    /// Tool-call id → its declared parent, present in `items` or not.
    parent_of: HashMap<&'a str, &'a str>,
    /// Declared parent id → the calls naming it.
    children_of: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> ToolHierarchy<'a> {
    pub(super) fn build(items: &'a [ChatItem]) -> Self {
        let mut index_of: HashMap<&'a str, usize> = HashMap::new();
        let mut parent_of: HashMap<&'a str, &'a str> = HashMap::new();
        let mut children_of: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        for (ix, item) in items.iter().enumerate() {
            let ChatItem::ToolCall(tc) = item else {
                continue;
            };
            let id = tc.id.as_str();
            index_of.entry(id).or_insert(ix);
            if let Some(parent) = tc.parent_tool_id.as_deref() {
                parent_of.insert(id, parent);
                children_of.entry(parent).or_default().push(id);
            }
        }
        Self {
            index_of,
            parent_of,
            children_of,
        }
    }

    /// Whether `items` holds a tool call with this id.
    pub(super) fn contains(&self, id: &str) -> bool {
        self.index_of.contains_key(id)
    }

    /// Whether this call renders inside a parent's card instead of earning a
    /// row of its own. A dangling parent id keeps it top-level, so a child of
    /// a call `items` never carried cannot vanish.
    pub(super) fn is_nested_child(&self, tc: &ToolCallItem) -> bool {
        tc.parent_tool_id
            .as_deref()
            .is_some_and(|pid| self.contains(pid))
    }

    /// `start`, then each declared ancestor above it, nearest first. Capped at
    /// [`SUBAGENT_NEST_DEPTH_CAP`] hops so a cycle terminates. Yields ancestors
    /// absent from `items` too: presence decides row ownership
    /// ([`Self::is_nested_child`]), not membership in a chain.
    pub(super) fn with_ancestors(&self, start: &'a str) -> impl Iterator<Item = &'a str> + '_ {
        std::iter::successors(Some(start), move |cur| self.parent_of.get(*cur).copied())
            .take(SUBAGENT_NEST_DEPTH_CAP + 1)
    }

    /// [`Self::with_ancestors`] without `start` itself.
    pub(super) fn ancestors(&self, start: &'a str) -> impl Iterator<Item = &'a str> + '_ {
        self.with_ancestors(start).skip(1)
    }

    /// The `items` index of the call that owns a row for `id`: itself when its
    /// parent is absent from `items`, else the nearest present ancestor.
    /// `None` when `id` is unknown or the walk exceeds the depth cap.
    pub(super) fn owning_row_index(&self, id: &str) -> Option<usize> {
        let mut current = id;
        for _ in 0..SUBAGENT_NEST_DEPTH_CAP {
            let ix = *self.index_of.get(current)?;
            match self.parent_of.get(current) {
                Some(parent) if self.contains(parent) => current = parent,
                _ => return Some(ix),
            }
        }
        None
    }

    /// Blocks a reveal puts back inside `root`'s card: each descendant `keeps`
    /// rejects whose own ancestors all survived it. A rejected node stands for
    /// its whole subtree, so the walk stops there rather than counting inside.
    ///
    /// Bounded by [`SUBAGENT_NEST_DEPTH_CAP`] the way the card's own recursion
    /// is, so the count names exactly the children that would have rendered.
    pub(super) fn cut_below(&self, root: &str, keeps: impl Fn(&str) -> bool) -> usize {
        let mut cut = 0;
        let mut frontier = vec![(root, 0usize)];
        while let Some((id, depth)) = frontier.pop() {
            if depth >= SUBAGENT_NEST_DEPTH_CAP {
                continue;
            }
            for child in self.children_of.get(id).into_iter().flatten() {
                if keeps(child) {
                    frontier.push((child, depth + 1));
                } else {
                    cut += 1;
                }
            }
        }
        cut
    }
}

#[cfg(test)]
mod tests;
