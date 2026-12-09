//! Shared picker behaviour — the invisible half of a "search and pick"
//! overlay: the typed query, which row is selected, filtering, keyboard
//! navigation, and key mapping.
//!
//! Imports no GPUI types, so every rule below is unit-testable without a
//! window. The visible half is [`crate::ui::picker_row`]; the keystroke
//! that reaches [`PickerState::on_key`] is decoded in
//! [`super::picker_key`], which is GPUI-facing and therefore separate.
//!
//! Deliberately *not* here: whether the overlay is open. A `bool` cannot
//! express the flow picker's `Closed | Choosing(_) | Stopping`, so this
//! type would either hold a flag that contradicts that enum or force the
//! flow picker to mirror one. Each view keeps its own openness.

use crate::{fuzzy::fuzzy_match, ui::theme};

/// Query + selection for one picker overlay. Plain data: the view clones
/// it into its `RenderOnce` overlay every frame.
#[derive(Default, Clone, Debug)]
pub(in crate::workspace) struct PickerState {
    query: String,
    focused_index: usize,
}

/// What a keystroke means to a picker. [`PickerState`] applies the query
/// and selection changes itself; everything with a side effect outside
/// the picker (activate, close, repaint) is the caller's to run.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::workspace) enum PickerKey {
    /// Query or selection changed here; the caller repaints.
    Changed,
    /// Not a picker key, so nothing changed and there is nothing to
    /// repaint. Still swallowed by the overlay — the axis is whether to
    /// repaint, not whether to consume.
    Unchanged,
    /// Enter — activate the focused row.
    Confirm,
    /// Escape — close the overlay.
    Dismiss,
}

/// The two keys that mean the same thing with or without a list.
///
/// A picker with no rows still has to answer both — the flow picker's
/// stop prompt reaches its stop through Enter — so this mapping cannot
/// live behind the list-key path, and owning it here is what keeps the
/// flow picker from carrying a second copy of it.
pub(in crate::workspace) fn overlay_key(key: &str) -> Option<PickerKey> {
    match key {
        "escape" => Some(PickerKey::Dismiss),
        "enter" => Some(PickerKey::Confirm),
        _ => None,
    }
}

impl PickerState {
    /// Back to "just opened": empty query, first row focused. Callers run
    /// this alongside seeding or dropping their own payload.
    pub fn reset(&mut self) {
        self.query.clear();
        self.focused_index = 0;
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// The query changed, so the old index no longer names the same row —
    /// start over at the top.
    fn append(&mut self, ch: char) {
        self.query.push(ch);
        self.focused_index = 0;
    }

    fn backspace(&mut self) {
        self.query.pop();
        self.focused_index = 0;
    }

    /// Move the focus to a row the mouse named. Clicking is the same
    /// gesture as arrowing there and pressing Enter, so it goes through
    /// the same field rather than a second path to the same decision.
    pub fn focus(&mut self, ix: usize) {
        self.focused_index = ix;
    }

    fn move_up(&mut self) {
        if self.focused_index > 0 {
            self.focused_index -= 1;
        }
    }

    fn move_down(&mut self, visible_len: usize) {
        if self.focused_index + 1 < visible_len {
            self.focused_index += 1;
        }
    }

    /// Never clamped against the current candidate set: every read goes
    /// through [`Self::visible`], where an out-of-range index resolves to
    /// `None` and the action no-ops.
    pub fn focused_index(&self) -> usize {
        self.focused_index
    }

    /// The single definition of "the rows on screen": `fuzzy_match`'s
    /// ranking of `labels`, capped at `PALETTE_MAX_VISIBLE` — which is
    /// also the row count `theme::PALETTE_MAX_HEIGHT` leaves room for.
    ///
    /// The cap is applied *after* the ranking. Capping the input first
    /// would drop the best match whenever it sits past the cap in the
    /// caller's order.
    ///
    /// The ranking hook is the *order of `labels`* — `fuzzy_match` keeps
    /// the input order for equal scores, so a caller that pre-sorts its
    /// candidates gets that as the secondary sort. No extra API.
    pub fn visible(&self, labels: &[impl AsRef<str>]) -> Vec<usize> {
        let mut matched = fuzzy_match(&self.query, labels);
        matched.truncate(theme::PALETTE_MAX_VISIBLE);
        matched
    }

    /// Map a keystroke onto a picker intent, applying the query or
    /// selection change it implies.
    ///
    /// `visible_len` is a parameter because "down" needs the on-screen
    /// row count, that count comes only from the labels, and
    /// `PickerState` does not own labels. The caller computes it via
    /// [`Self::visible`] and passes it in.
    pub fn on_key(&mut self, key: &str, ch: Option<char>, visible_len: usize) -> PickerKey {
        if let Some(k) = overlay_key(key) {
            return k;
        }
        match key {
            "up" => {
                self.move_up();
                PickerKey::Changed
            }
            "down" => {
                self.move_down(visible_len);
                PickerKey::Changed
            }
            "backspace" => {
                self.backspace();
                PickerKey::Changed
            }
            // Printable ASCII only: the query is a key-down accumulator,
            // and AGENTS.md pitfall #4 forbids routing IME text through
            // one — so anything an IME would compose is dropped rather
            // than appended half-formed. Detail in the test below.
            _ => match ch {
                Some(ch) if ch.is_ascii_graphic() || ch == ' ' => {
                    self.append(ch);
                    PickerKey::Changed
                }
                _ => PickerKey::Unchanged,
            },
        }
    }
}

#[cfg(test)]
mod tests;
