//! Character-level text-selection model for the file viewer (GPUI-free).
//!
//! `CharPos` / `CharSelection` / `SelectionDrag` encode the selection state, and
//! the `PaneFileView` mouse/drag handlers that mutate it live alongside them.
//! Rendering and workspace ops reach these types through the re-exports in the
//! parent module.

use std::ops::Range;

use super::{FileViewMode, PaneFileContent, PaneFileView};

/// A byte position within a visual row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct CharPos {
    pub row: usize,
    /// UTF-8 byte offset within `VisualRow::content`.
    pub byte: usize,
}

/// A character-level selection range. `anchor` is fixed; `active` moves with
/// the cursor during drag. Either end may come first — use `ordered()` to
/// get `(start, end)` in document order.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::workspace) struct CharSelection {
    pub anchor: CharPos,
    pub active: CharPos,
}

impl CharSelection {
    /// True when the anchor and active ends coincide (zero-width selection).
    pub(in crate::workspace) fn is_empty(&self) -> bool {
        self.anchor == self.active
    }

    /// Return `(start, end)` in document order (start.row ≤ end.row).
    pub(in crate::workspace) fn ordered(&self) -> (&CharPos, &CharPos) {
        if self.anchor.row < self.active.row
            || (self.anchor.row == self.active.row && self.anchor.byte <= self.active.byte)
        {
            (&self.anchor, &self.active)
        } else {
            (&self.active, &self.anchor)
        }
    }

    /// The selected byte range within `row`, or `None` when the row is not selected.
    ///
    /// `row_len` is `VisualRow::content.len()`. Bytes are clamped to `row_len`
    /// so out-of-bounds anchors from a previous content update are harmless.
    pub(super) fn byte_range_for_row(&self, row: usize, row_len: usize) -> Option<Range<usize>> {
        let (start, end) = self.ordered();
        if row < start.row || row > end.row {
            return None;
        }
        let start_byte = if row == start.row {
            start.byte.min(row_len)
        } else {
            0
        };
        let end_byte = if row == end.row {
            end.byte.min(row_len)
        } else {
            row_len
        };
        if start_byte >= end_byte {
            return None;
        }
        Some(start_byte..end_byte)
    }
}

/// A markdown block press held until a link declines it: the block it
/// landed on and whether Shift extended the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct BlockPress {
    pub(in crate::workspace) block_idx: usize,
    pub(in crate::workspace) shift: bool,
}

/// File-viewer text-selection drag state, as an enum rather than a
/// `bool`/`Option` flag pair so only the three valid states are representable.
#[derive(Default, Clone, Debug, PartialEq)]
pub(in crate::workspace) enum SelectionDrag {
    #[default]
    None,
    /// Button held, dragging. `sel.anchor` fixed, `sel.active` tracks the cursor.
    InProgress(CharSelection),
    /// Button released but anchor retained — shift+click can extend from `sel.anchor`.
    Complete(CharSelection),
}

impl SelectionDrag {
    /// The current selection range, regardless of drag phase. `None` when there
    /// is no selection (Cmd+C then copies all visible rows).
    pub(in crate::workspace) fn char_selection(&self) -> Option<&CharSelection> {
        match self {
            Self::InProgress(sel) | Self::Complete(sel) => Some(sel),
            Self::None => None,
        }
    }

    /// The fixed end of the current selection, or `None` when there is none.
    pub(super) fn anchor(&self) -> Option<CharPos> {
        self.char_selection().map(|s| s.anchor)
    }

    /// True while the left button is held (drag-select in progress).
    pub(super) fn is_in_progress(&self) -> bool {
        matches!(self, Self::InProgress(_))
    }
}

impl PaneFileView {
    /// Apply a mouse-down hit. `shift=true` extends the existing selection
    /// from the retained anchor (or `hit` if no anchor) to `hit` and settles
    /// immediately — a shift+click adjusts the selection without starting a
    /// drag. Otherwise resets anchor + selection to `hit` and starts a drag.
    /// Mirrors [`Self::handle_block_mouse_down`]. Caller is responsible for
    /// `cx.notify()` afterwards.
    pub(in crate::workspace) fn handle_mouse_down(&mut self, hit: CharPos, shift: bool) {
        self.selection_drag = if shift {
            let anchor = self.selection_drag.anchor().unwrap_or(hit);
            SelectionDrag::Complete(CharSelection {
                anchor,
                active: hit,
            })
        } else {
            SelectionDrag::InProgress(CharSelection {
                anchor: hit,
                active: hit,
            })
        };
    }

    /// Apply a mouse-move event during (or after) a drag-select.
    /// Returns `true` when internal state changed so the caller can
    /// decide whether to `cx.notify()`. Branch order:
    ///   1. not in progress → noop (false)
    ///   2. button released → settle to `Complete` (or `None` if empty) (true)
    ///   3. cursor outside hitbox → noop (false)
    ///   4. new selection differs from current → set (true)
    ///   5. otherwise → noop (false)
    pub(in crate::workspace) fn handle_mouse_drag(
        &mut self,
        active: CharPos,
        still_pressed: bool,
        hovered: bool,
    ) -> bool {
        if !self.selection_drag.is_in_progress() {
            return false;
        }
        if !still_pressed {
            // Release detected on a (possibly lazy) move event. Settle to the
            // last confirmed position via the shared path — never adopt this
            // event's `active`, which may be wherever the cursor drifted after
            // the button came up (the file viewer has no pane-local mouse-up
            // handler; the workspace-level one also routes through here).
            return self.end_selection_drag();
        }
        if !hovered {
            return false;
        }
        let Some(anchor) = self.selection_drag.anchor() else {
            return false;
        };
        let new_sel = CharSelection { anchor, active };
        if self.selection_drag.char_selection() != Some(&new_sel) {
            self.selection_drag = SelectionDrag::InProgress(new_sel);
            return true;
        }
        false
    }

    /// Select every visible row (Cmd+A). Anchors at the first row and extends
    /// past the end of the last row. Returns `true` when a selection was made
    /// so the caller can `cx.notify()`; `false` when there is nothing to select.
    pub(in crate::workspace) fn select_all(&mut self) -> bool {
        let n = self.visible_row_count();
        if n == 0 {
            return false;
        }
        self.selection_drag = SelectionDrag::Complete(CharSelection {
            anchor: CharPos { row: 0, byte: 0 },
            active: CharPos {
                row: n - 1,
                byte: usize::MAX,
            },
        });
        true
    }

    /// Settle an in-progress drag on button release: a non-empty range becomes
    /// `Complete` (anchor retained for shift+click), an empty range collapses to
    /// `None`. Returns `true` when state changed; a no-op when not dragging.
    pub(in crate::workspace) fn end_selection_drag(&mut self) -> bool {
        if !self.selection_drag.is_in_progress() {
            return false;
        }
        self.selection_drag = match self.selection_drag.char_selection() {
            Some(sel) if !sel.is_empty() => SelectionDrag::Complete(sel.clone()),
            _ => SelectionDrag::None,
        };
        true
    }

    /// Block-level mouse-down for the Markdown preview (selection is row-granular,
    /// `byte` is always 0). `shift=true` extends from the retained anchor and
    /// completes immediately; otherwise it starts a fresh in-progress drag.
    pub(super) fn handle_block_mouse_down(&mut self, block_idx: usize, shift: bool) {
        let pos = CharPos {
            row: block_idx,
            byte: 0,
        };
        self.selection_drag = if shift {
            let anchor = self.selection_drag.anchor().unwrap_or(pos);
            SelectionDrag::Complete(CharSelection {
                anchor,
                active: pos,
            })
        } else {
            SelectionDrag::InProgress(CharSelection {
                anchor: pos,
                active: pos,
            })
        };
    }

    /// Block-level mouse-move for the Markdown preview. While the left button is
    /// held the active end tracks `block_idx`; once released the drag settles via
    /// [`Self::end_selection_drag`]. Returns `true` when state changed.
    pub(super) fn handle_block_mouse_move(&mut self, block_idx: usize, left_pressed: bool) -> bool {
        if !self.selection_drag.is_in_progress() {
            return false;
        }
        if !left_pressed {
            return self.end_selection_drag();
        }
        let Some(anchor) = self.selection_drag.anchor() else {
            return false;
        };
        let active = CharPos {
            row: block_idx,
            byte: 0,
        };
        let new_sel = CharSelection { anchor, active };
        if self.selection_drag.char_selection() != Some(&new_sel) {
            self.selection_drag = SelectionDrag::InProgress(new_sel);
            return true;
        }
        false
    }

    /// Markdown block pointer move. `pending` is a press queued on another
    /// block, committed now that the pointer has left it;
    /// the drag then tracks `block_idx`. Returns `true` when state changed.
    pub(in crate::workspace) fn markdown_block_drag_move(
        &mut self,
        pending: Option<BlockPress>,
        block_idx: usize,
        left_pressed: bool,
    ) -> bool {
        let mut changed = false;
        if let Some(press) = pending {
            self.handle_block_mouse_down(press.block_idx, press.shift);
            changed = true;
        }
        changed |= self.handle_block_mouse_move(block_idx, left_pressed);
        changed
    }

    /// Markdown block pointer release over `block_idx`. A press no link
    /// consumed is committed (extended to `block_idx` when
    /// released elsewhere), then the drag settles. Returns `true` when state
    /// changed.
    pub(in crate::workspace) fn markdown_block_drag_release(
        &mut self,
        pending: Option<BlockPress>,
        block_idx: usize,
    ) -> bool {
        let mut changed = false;
        if let Some(press) = pending {
            self.handle_block_mouse_down(press.block_idx, press.shift);
            if !press.shift && press.block_idx != block_idx {
                self.handle_block_mouse_move(block_idx, true);
            }
            changed = true;
        }
        changed |= self.end_selection_drag();
        changed
    }

    /// Number of selectable units. Used by Cmd+A select-all.
    pub(super) fn visible_row_count(&self) -> usize {
        if let PaneFileContent::LoadedMarkdown { blocks, .. } = &self.content
            && self.view_mode == FileViewMode::Preview
        {
            return blocks.len();
        }
        self.active_rows().len()
    }
}

#[cfg(test)]
mod tests;
