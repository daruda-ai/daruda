// SPDX-License-Identifier: AGPL-3.0-only
//! Viewport scroll-lock state that combines the "is the user reading
//! scrollback?" flag with the absolute-line anchor that keeps the
//! reading position stable across IND / SU grid scrolls.
//!
//! [`ViewportLock::Live`] means the viewport follows live PTY output.
//! [`ViewportLock::Pinned`] means the user has scrolled away; the
//! `anchor` field records the absolute line index of the viewport top
//! so [`crate::view::TerminalView`] can re-seek it whenever the grid
//! shifts underneath.
//!
//! The lock is released by:
//! - OSC 133 A (`check_prompt_arrived`) — the shell signals a new prompt.
//! - Alt-screen entry or exit — the screen buffer switches.
//! - RIS (full terminal reset) — the session is torn down.
//! - Explicit "scroll to bottom" action (`snap_to_bottom`).
//! - Any PTY input from the user (key press, macro, IME commit).

/// An ever-increasing absolute line index (`overflow + screen_row`).
pub type AbsLineIndex = u64;

/// How many rows above the true bottom still count as "at the live edge"
/// for auto-follow. iTerm2 / zed / Alacritty use an exact bottom (slack 0);
/// daruda allows a small slack so a one-row nudge while output streams does
/// not break follow. To intentionally pin and read, scroll up past the slack.
pub(crate) const FOLLOW_SLACK_ROWS: u32 = 1;

/// Whether the viewport sits at (or within `slack` rows of) the live bottom,
/// given the viewport-top `offset`, the visible row count `rows`, and the
/// `total` row count (scrollback + grid), all in absolute screen-row units.
///
/// Written as `offset + rows + slack >= total` (left side grows) rather than
/// `offset + rows >= total - slack` so it never underflows when `total` is
/// smaller than `slack` (no-scrollback case).
pub(crate) fn at_live_edge(offset: u32, rows: u32, total: u32, slack: u32) -> bool {
    offset + rows + slack >= total
}

/// Viewport scroll-lock state.
///
/// Combining the boolean "user scrolled" flag with the anchor into one
/// type makes the invariant `is_locked() == anchor().is_some()` a
/// structural fact rather than a caller convention.
#[derive(Default)]
pub enum ViewportLock {
    /// The viewport follows live PTY output (default).
    #[default]
    Live,
    /// The user has manually scrolled away from the bottom.
    /// `anchor` is the absolute line index of the viewport top row.
    Pinned { anchor: AbsLineIndex },
}

impl ViewportLock {
    /// Enter scroll-lock mode at `abs_y`.  Overwrites any existing anchor.
    pub fn lock(&mut self, abs_y: AbsLineIndex) {
        *self = Self::Pinned { anchor: abs_y };
    }

    /// Leave scroll-lock mode; the viewport resumes following live output.
    pub fn unlock(&mut self) {
        *self = Self::Live;
    }

    /// Return the current anchor, or `None` when the viewport is live.
    pub fn anchor(&self) -> Option<AbsLineIndex> {
        match self {
            Self::Pinned { anchor } => Some(*anchor),
            Self::Live => None,
        }
    }

    /// `true` when the viewport is locked to an absolute line.
    pub fn is_locked(&self) -> bool {
        matches!(self, Self::Pinned { .. })
    }
}

#[cfg(test)]
mod tests;
