//! Background run coalescing (GPUI-free, pure logic).
//!
//! ghostty_vt already returns `StyleRun`s that are RLE-compressed on
//! (fg, bg, flags). Adjacent runs sharing the **same background** but
//! differing in fg/flags still produce separate `PaintQuad`s in the old
//! prepaint path, which inflates draw calls on heavily-styled output
//! (e.g. diff hunks, selection overlay, search highlights).
//!
//! This module exposes `merge_bg_runs`, which flattens a row's style runs
//! into a minimal list of `BgSpan { start_col, end_col, bg }`:
//!
//!   * runs whose `bg == default_bg` are dropped (default fill is painted
//!     once for the whole viewport);
//!   * runs that share a bg and are column-adjacent (`prev.end + 1 ==
//!     next.start`) are coalesced into one span.
//!
//! The Alacritty `rects.rs` batch builder and iTerm2's
//! `BackgroundColorRenderer` both rely on the same "same-color adjacency"
//! observation, so keeping the helper pure lets us mirror those code paths
//! without dragging GPUI types into the logic.

use ghostty_vt::{Rgb, StyleRun};

/// One contiguous horizontal run of cells sharing a single background color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BgSpan {
    pub start_col: u16,
    pub end_col: u16,
    pub bg: Rgb,
}

/// Merge adjacent runs with the same background color, skipping
/// default-background cells.
///
/// `runs` is expected to be the output of
/// `TerminalSession::dump_viewport_row_style_runs`, i.e. already sorted by
/// ascending `start_col` with no overlaps and no gaps between runs.
pub(super) fn merge_bg_runs(runs: &[StyleRun], default_bg: Rgb) -> Vec<BgSpan> {
    let mut out: Vec<BgSpan> = Vec::new();
    for run in runs {
        if run.bg == default_bg {
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.bg == run.bg
            && last.end_col.saturating_add(1) == run.start_col
        {
            last.end_col = run.end_col;
            continue;
        }
        out.push(BgSpan {
            start_col: run.start_col,
            end_col: run.end_col,
            bg: run.bg,
        });
    }
    out
}

/// Build a gap-free span list covering every column from 1 to `total_cols`.
///
/// Used in transparent mode so every cell has exactly one background quad and
/// Metal alpha does not accumulate past `background_alpha` (the blend formula
/// is `result_alpha = src_alpha + dst_alpha`; two overlapping quads at 0.6
/// would yield 1.2 → fully opaque).
///
/// Algorithm:
/// 1. Merge adjacent same-colour runs (including default_bg ones).
/// 2. Fill leading, inter-span, and trailing gaps with `default_bg`.
///
/// An empty `runs` slice produces a single full-row `default_bg` span.
//
// Slated for transparent-mode background painting; not wired yet.
// Kept here so the algorithm + invariants survive between then and now;
// until then only the visual tests' coverage probe calls it.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn merge_bg_runs_transparent(
    runs: &[StyleRun],
    total_cols: u16,
    default_bg: Rgb,
) -> Vec<BgSpan> {
    // Step 1 — merge same-colour adjacent runs.
    let mut merged: Vec<BgSpan> = Vec::new();
    for run in runs {
        if let Some(last) = merged.last_mut()
            && last.bg == run.bg
            && last.end_col.saturating_add(1) == run.start_col
        {
            last.end_col = run.end_col;
            continue;
        }
        merged.push(BgSpan {
            start_col: run.start_col,
            end_col: run.end_col,
            bg: run.bg,
        });
    }

    // Step 2 — fill any gaps so coverage is contiguous 1..=total_cols.
    let mut out: Vec<BgSpan> = Vec::new();
    let mut cursor: u16 = 1;
    for span in &merged {
        if cursor < span.start_col {
            out.push(BgSpan {
                start_col: cursor,
                end_col: span.start_col - 1,
                bg: default_bg,
            });
        }
        out.push(*span);
        cursor = span.end_col.saturating_add(1);
    }
    if cursor <= total_cols {
        out.push(BgSpan {
            start_col: cursor,
            end_col: total_cols,
            bg: default_bg,
        });
    }
    out
}

#[cfg(test)]
mod tests;
