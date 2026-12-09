//! Fold state with explicit user overrides over pane defaults.

// Item-index keys require append-only item order. Clear FoldState before
// removing or reordering items.

use std::collections::HashMap;

use super::pane_choice::PaneChoice;
use super::rows::tail::TailLevel;
use daruda_transcript::fold_mode::{BlockRule, FoldBlock, FoldMode, TurnPosition};
use daruda_transcript::tool_category::ToolCategory;

/// Stable identity of a foldable block.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FoldKey {
    Assistant(usize),
    Thinking(usize),
    /// Retained context, disclosed independently of response fold rules: a
    /// compaction's summary, or the record a restored switch divider carries.
    Retained(usize),
    /// Settled permission details, independent of transcript fold presets.
    Permission(usize),
    Tool(String),
    Diff(String),
    ToolRawInput(String),
    Subagent(String),
    ToolGroup(String),
    ThinkingGroup(usize),
    Response(usize),
    Tail(usize),
    /// One tool group's own recent-steps boundary, keyed like
    /// [`FoldKey::ToolGroup`] by the group's first call. Chip-owned, so it is
    /// no more a mode-controlled block than [`FoldKey::Tail`] is.
    ToolGroupTail(String),
    /// One subagent card's own recent-steps boundary, keyed by the parent call.
    /// Its children own no row, so this boundary lives inside the card — the
    /// same place [`FoldKey::ToolRawInput`]'s disclosure does.
    SubagentTail(String),
    Filtered(usize),
    /// A long user prompt, keyed by its item. Open while its turn runs, folded
    /// once that turn settles — see `FoldState::settle_prompts_through`.
    UserPrompt(usize),
}

impl FoldKey {
    /// The mode-controlled block, if this key is not owned by another chip.
    fn block(&self) -> Option<FoldBlock> {
        match self {
            FoldKey::Assistant(_) => Some(FoldBlock::Assistant),
            FoldKey::Thinking(_) => Some(FoldBlock::Thinking),
            FoldKey::Tool(_) => Some(FoldBlock::Tool),
            FoldKey::Diff(_) => Some(FoldBlock::Diff),
            FoldKey::ToolRawInput(_) => Some(FoldBlock::RawInput),
            FoldKey::Subagent(_) => Some(FoldBlock::Subagent),
            FoldKey::ToolGroup(_) => Some(FoldBlock::ToolGroup),
            FoldKey::ThinkingGroup(_) => Some(FoldBlock::ThinkingGroup),
            FoldKey::Response(_) => Some(FoldBlock::Response),
            FoldKey::Tail(_)
            | FoldKey::Permission(_)
            | FoldKey::Retained(_)
            | FoldKey::ToolGroupTail(_)
            | FoldKey::SubagentTail(_)
            | FoldKey::Filtered(_)
            | FoldKey::UserPrompt(_) => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct FoldContext {
    active: bool,
    position: TurnPosition,
    tool_category: Option<ToolCategory>,
}

impl FoldContext {
    #[cfg(test)]
    pub(super) fn past(active: bool) -> Self {
        Self {
            active,
            position: TurnPosition::Past,
            tool_category: None,
        }
    }

    #[cfg(test)]
    pub(super) fn last(active: bool) -> Self {
        Self {
            active,
            position: TurnPosition::Last,
            tool_category: None,
        }
    }

    pub(super) fn new(position: TurnPosition, active: bool) -> Self {
        Self {
            active,
            position,
            tool_category: None,
        }
    }

    pub(super) fn with_tool_category(mut self, category: ToolCategory) -> Self {
        self.tool_category = Some(category);
        self
    }
}

/// Fold state for one conversation: the pane's mode plus explicit user choices.
#[derive(Default)]
pub(crate) struct FoldState {
    /// Present = an explicit user choice; absent = the mode's rule decides.
    /// Nothing but a user gesture writes here.
    overrides: HashMap<FoldKey, bool>,
    /// The one response a prompt send froze open so the prose being read is not
    /// yanked away. Machine-written, so it stays out of `overrides` and holds
    /// only the newest run start — see [`Self::hold_response`].
    held_response: Option<usize>,
    /// The newest prompt whose turn has settled. Machine-written at the settle
    /// edge, where every row is remeasured, so a prompt never changes height
    /// mid-turn where nothing would remeasure it.
    settled_prompt: Option<usize>,
    mode: PaneChoice<FoldMode>,
}

impl FoldState {
    pub(crate) fn with_mode(mode: FoldMode) -> Self {
        Self {
            overrides: HashMap::new(),
            held_response: None,
            settled_prompt: None,
            mode: PaneChoice::Seeded(mode),
        }
    }

    pub(crate) fn mode(&self) -> FoldMode {
        self.mode.value()
    }

    pub(crate) fn chosen_mode(&self) -> Option<FoldMode> {
        self.mode.chosen()
    }

    /// The mode together with whether it is still config's. The Activity Bar
    /// reads both — the label from one, the overridden mark from the other.
    pub(super) fn mode_choice(&self) -> PaneChoice<FoldMode> {
        self.mode
    }

    /// Follow a reloaded config default. A mode the user picked is untouched.
    pub(super) fn reseed_mode(&mut self, mode: FoldMode) {
        self.mode.reseed(mode);
    }

    pub(crate) fn set_mode(&mut self, mode: FoldMode) {
        self.decide_mode(PaneChoice::Chosen(mode));
    }

    /// Drop the pane's own mode and follow the configured default again.
    pub(super) fn reset_mode(&mut self, mode: FoldMode) {
        self.decide_mode(PaneChoice::Seeded(mode));
    }

    /// Keep the mode on screen but as config's own — what saving it as the
    /// agent default leaves behind. Nothing is decided, so the send-time hold
    /// that [`Self::reset_mode`] releases stays.
    pub(super) fn follow_current_mode(&mut self) {
        self.mode = PaneChoice::Seeded(self.mode.value());
    }

    fn decide_mode(&mut self, mode: PaneChoice<FoldMode>) {
        self.mode = mode;
        // Deciding the mode — picking one or handing the axis back to config —
        // is a statement about the whole transcript, so it supersedes the
        // transient send-time hold. User overrides survive it.
        self.held_response = None;
    }

    /// Freeze the response starting at `run_start` open until the next send, or
    /// release the hold with `None`. Ranks below a user override and above the
    /// mode default, and replaces any previous hold — only the newest response
    /// is ever held.
    pub(super) fn hold_response(&mut self, run_start: Option<usize>) {
        self.held_response = run_start;
    }

    /// Every prompt at or before `prompt_ix` has had its turn settle. Only moves
    /// forward: a settle never reopens an earlier prompt.
    pub(super) fn settle_prompts_through(&mut self, prompt_ix: usize) {
        self.settled_prompt = Some(
            self.settled_prompt
                .map_or(prompt_ix, |ix| ix.max(prompt_ix)),
        );
    }

    /// The rule that folds `key`, or `None` for a chip-owned key.
    fn rule_for(&self, key: &FoldKey, ctx: FoldContext) -> Option<BlockRule> {
        let mode = self.mode.value();
        match key {
            // A card always folds by its category; `Other` covers a key whose
            // call is gone.
            FoldKey::Tool(_) => Some(mode.tool_rule(
                ctx.position,
                ctx.tool_category.unwrap_or(ToolCategory::Other),
            )),
            _ => key.block().and_then(|block| mode.rule(ctx.position, block)),
        }
    }

    pub(super) fn is_expanded(&self, key: &FoldKey, ctx: FoldContext) -> bool {
        if let Some(expanded) = self.overrides.get(key) {
            return *expanded;
        }
        if matches!(key, FoldKey::Response(_)) && self.folds_history(ctx) {
            return false;
        }
        if matches!(key, FoldKey::Response(run_start) if self.held_response == Some(*run_start)) {
            return true;
        }
        if let FoldKey::UserPrompt(ix) = key {
            return self.settled_prompt.is_none_or(|settled| *ix > settled);
        }
        // Chip-owned bulk stays folded until the user reveals it.
        self.rule_for(key, ctx)
            .is_some_and(|rule| rule.is_expanded(ctx.active))
    }

    pub(super) fn folds_history(&self, ctx: FoldContext) -> bool {
        self.mode.value().collapse_history() && ctx.position == TurnPosition::Past && !ctx.active
    }

    pub(super) fn set_expanded(&mut self, key: FoldKey, expanded: bool, ctx: FoldContext) -> bool {
        if self.is_expanded(&key, ctx) == expanded {
            return false;
        }
        self.overrides.insert(key, expanded);
        true
    }

    #[cfg(test)]
    pub(super) fn toggle(&mut self, key: FoldKey, ctx: FoldContext) {
        let expanded = !self.is_expanded(&key, ctx);
        self.set_expanded(key, expanded, ctx);
    }

    /// Forget what names an item at or past `len`, as the transcript is cut
    /// there; `index_of` resolves a key against the transcript *before* the
    /// cut, and a key it cannot place names nothing worth keeping. An anchor
    /// still naming a kept item survives: the person goes on reading what
    /// remains, and dropping the settled prompt would unfold every prompt
    /// above the cut. A caller about to rebuild that turn releases them
    /// ([`Self::release_anchors`]).
    pub(super) fn truncate(&mut self, len: usize, index_of: impl Fn(&FoldKey) -> Option<usize>) {
        self.overrides
            .retain(|key, _| index_of(key).is_some_and(|ix| ix < len));
        self.held_response = self.held_response.filter(|&ix| ix < len);
        // Every prompt before a cut settled prompt had settled too.
        self.settled_prompt = self.settled_prompt.and_then(|ix| {
            if ix < len {
                Some(ix)
            } else {
                len.checked_sub(1)
            }
        });
    }

    pub(super) fn clear_overrides(&mut self) {
        self.overrides.clear();
        // The anchors are item indices, invalid once the conversation is dropped.
        self.release_anchors();
    }

    /// Drop the held response and settled prompt — anchors into the turn being
    /// read, which a caller replacing that turn invalidates.
    pub(super) fn release_anchors(&mut self) {
        self.held_response = None;
        self.settled_prompt = None;
    }

    /// The reveals one level of the recent-steps axis granted: the step level
    /// owns a response's own boundary, the call level owns each tool group's
    /// and each subagent card's. Changing a window invalidates every reveal it
    /// granted — and only those, so narrowing the steps leaves a group the user
    /// opened by hand still open.
    pub(super) fn clear_tail_reveals(&mut self, level: TailLevel) -> bool {
        self.clear_matching_overrides(|key| match level {
            TailLevel::Steps => matches!(key, FoldKey::Tail(_)),
            TailLevel::Calls => {
                matches!(key, FoldKey::ToolGroupTail(_) | FoldKey::SubagentTail(_))
            }
        })
    }

    pub(super) fn clear_filter_reveals(&mut self) -> bool {
        self.clear_matching_overrides(|key| matches!(key, FoldKey::Filtered(_)))
    }

    fn clear_matching_overrides(&mut self, matches: impl Fn(&FoldKey) -> bool) -> bool {
        let old_len = self.overrides.len();
        self.overrides.retain(|key, _| !matches(key));
        self.overrides.len() != old_len
    }

    pub(super) fn set_all(&mut self, keys: impl IntoIterator<Item = FoldKey>, expanded: bool) {
        for key in keys {
            self.overrides.insert(key, expanded);
        }
    }
}

#[cfg(test)]
mod tests;
