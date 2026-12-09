//! Viewport overlay helpers.
//!
//! Small visual primitives shared by every overlay that floats above
//! the terminal grid — search highlights, prompt-mark gutter, bell
//! flash, prompt-jump wrap flash. Keeping them separate avoids
//! re-duplicating viewport-row math and time-bounded quad checks
//! across each overlay's `build_*` method.

use gpui::PaintQuad;

/// Map an absolute screen row to its 0-based index within the
/// currently visible viewport, or `None` when the row lies outside.
/// Shared by search highlights and prompt gutter marks so the
/// "row ∈ [viewport_top, viewport_top + rows)" guard is not
/// duplicated (and doesn't drift) across overlays.
pub(crate) fn screen_row_to_visible(
    row: u32,
    viewport_top: u32,
    viewport_rows: u32,
) -> Option<u32> {
    // `then_some(row - viewport_top)` would evaluate the subtraction
    // even when the predicate is false — underflows in debug builds
    // when `row < viewport_top` (a search/prompt mark sitting in
    // scrollback above or below the visible region). `then(|| …)`
    // is lazy. Also guard the upper bound with `checked_add` so
    // `viewport_top + rows` cannot wrap.
    let viewport_bottom = viewport_top.checked_add(viewport_rows)?;
    (row >= viewport_top && row < viewport_bottom).then(|| row - viewport_top)
}

/// Absolute (unified-frame) screen row of a 1-indexed live-grid row.
///
/// The live grid sits below `line_buffer` scrollback in the unified
/// frame, so grid row `1` maps to `total_rows - viewport_rows`. Pair
/// with [`screen_row_to_visible`] to place grid-anchored overlays
/// (cursor, IME preedit) correctly when the viewport is scrolled into
/// history — without this shift they paint at `grid_row - 1`, landing on
/// scrollback content rather than the live grid.
///
/// Returns `None` when `grid_row_1indexed == 0`. The grid is 1-indexed
/// (`1..=rows`), so 0 is always a caller bug — usually a stale 0-indexed
/// value smuggled in from a different coordinate space. A naked
/// `saturating_sub(1)` would silently collapse `0` and `1` to the same
/// screen row, masking the bug; surfacing `None` forces the caller to
/// either fix the conversion or skip the paint.
pub(crate) fn grid_row_to_screen_row(
    grid_row_1indexed: u16,
    total_rows: u32,
    viewport_rows: u32,
) -> Option<u32> {
    let zero_indexed = u32::from(grid_row_1indexed.checked_sub(1)?);
    Some(
        total_rows
            .saturating_sub(viewport_rows)
            .saturating_add(zero_indexed),
    )
}

/// Build a time-limited overlay quad only while `deadline` is in the
/// future. Centralises the bell / prompt-jump flash pattern so the
/// `Instant::now() < until` check isn't open-coded at every call site.
pub(crate) fn flash_overlay_if_active<F>(
    deadline: Option<std::time::Instant>,
    build: F,
) -> Option<PaintQuad>
where
    F: FnOnce() -> PaintQuad,
{
    deadline
        .filter(|&until| std::time::Instant::now() < until)
        .map(|_| build())
}

#[cfg(test)]
mod tests;
