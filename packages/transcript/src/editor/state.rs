//! What the fold editor remembers between frames, as distinct from the matrix
//! it edits.

use crate::display_filter::FilterAxis;
use crate::fold_mode::{FoldMode, FoldPreset, TurnPosition};

/// Which disclosures are open and the hand-edited matrix `Custom` re-selects.
///
/// Neither is part of the value: a host that persists the mode does not persist
/// these, and two hosts editing the same agent each keep their own. That is why
/// the editor reads this rather than deriving it — the matrix `Custom` points
/// at is a history of *this* editor, not a property of the mode.
///
/// Every disclosure starts closed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FoldEditorState {
    history_rules_open: bool,
    recent_tools_open: bool,
    past_tools_open: bool,
    custom: Option<FoldMode>,
}

impl FoldEditorState {
    /// Whether the previous-response overrides are shown.
    pub fn history_rules_open(self) -> bool {
        self.history_rules_open
    }

    pub fn toggle_history_rules(&mut self) {
        self.history_rules_open = !self.history_rules_open;
    }

    /// Whether the per-category tool rows under `turn`'s section are shown.
    pub fn tools_open(self, turn: TurnPosition) -> bool {
        match turn {
            TurnPosition::Last => self.recent_tools_open,
            TurnPosition::Past => self.past_tools_open,
        }
    }

    pub fn toggle_tools(&mut self, turn: TurnPosition) {
        let open = match turn {
            TurnPosition::Last => &mut self.recent_tools_open,
            TurnPosition::Past => &mut self.past_tools_open,
        };
        *open = !*open;
    }

    pub fn custom(self) -> Option<FoldMode> {
        self.custom
    }

    /// Record a move from `current` to `next`, keeping `Custom` pointed at the
    /// latest hand-edited matrix. Pressing the already-selected `Custom`
    /// segment then re-applies that matrix instead of resurrecting an older
    /// edit, and picking a preset does not throw the edit away.
    pub fn remember(&mut self, current: FoldMode, next: FoldMode) {
        match (current.preset(), next.preset()) {
            (_, None) => self.custom = Some(next),
            (None, Some(_)) => self.custom = Some(current),
            (Some(_), Some(_)) => {}
        }
    }

    /// Leaving the edited matrix for `target`, as the reset footer does.
    ///
    /// Separate from [`Self::remember`] because the arrival is a hand-back, not
    /// a pick: `target` can itself be a matrix, and that one is where the axis
    /// is *going*, so it must not become the recall.
    pub fn remember_before_reset(&mut self, current: FoldMode, target: FoldMode) {
        if current.preset().is_none() && current != target {
            self.custom = Some(current);
        }
    }

    /// The matrix a preset-strip segment applies to `current`. `None` is the
    /// `Custom` segment, which has a target only once something has been
    /// hand-edited — the strip disables it until then. The history flag is not
    /// part of the matrix, so the segment keeps the one `current` has.
    pub fn segment_target(self, preset: Option<FoldPreset>, current: FoldMode) -> Option<FoldMode> {
        let matrix = match preset {
            Some(preset) => preset.mode(),
            None => self.custom?,
        };
        Some(matrix.with_collapse_history(current.collapse_history()))
    }
}

/// Which Visible-items sections have their child rows shut.
///
/// Presentation only, like [`FoldEditorState`]: a shut section still filters
/// exactly as its checkboxes say. Every section starts open, so a fresh editor
/// shows every facet it can change.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FilterEditorState {
    shut: [bool; FilterAxis::ALL.len()],
}

impl FilterEditorState {
    pub(crate) fn is_open(self, axis: FilterAxis) -> bool {
        !self.shut[axis_slot(axis)]
    }

    pub fn toggle(&mut self, axis: FilterAxis) {
        let slot = &mut self.shut[axis_slot(axis)];
        *slot = !*slot;
    }
}

fn axis_slot(axis: FilterAxis) -> usize {
    match axis {
        FilterAxis::Kind => 0,
        FilterAxis::Reply => 1,
        FilterAxis::Tool => 2,
    }
}

#[cfg(test)]
mod tests;
