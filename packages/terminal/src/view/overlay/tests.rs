use super::*;

#[test]
fn screen_row_to_visible_does_not_underflow_when_row_is_above_viewport() {
    // Rows in scrollback (row < viewport_top) must return None without
    // evaluating `row - viewport_top`, which would panic on debug builds.
    assert_eq!(screen_row_to_visible(5, 10, 24), None);
    assert_eq!(screen_row_to_visible(0, 100, 24), None);
}

#[test]
fn screen_row_to_visible_inside_viewport_returns_offset() {
    assert_eq!(screen_row_to_visible(12, 10, 24), Some(2));
    assert_eq!(screen_row_to_visible(10, 10, 24), Some(0));
}

#[test]
fn screen_row_to_visible_returns_none_at_or_past_bottom() {
    assert_eq!(screen_row_to_visible(34, 10, 24), None);
}

#[test]
fn screen_row_to_visible_handles_overflow_in_bottom_calculation() {
    assert_eq!(screen_row_to_visible(0, u32::MAX, 1), None);
}

#[test]
fn grid_row_offsets_by_scrollback_height() {
    for (grid_row, total, rows, expected) in [
        // 3-row grid under 5 rows of scrollback (total = 8).
        (1, 8, 3, 5),
        (3, 8, 3, 7),
        // total_rows == viewport_rows: the grid is the whole frame.
        (1, 3, 3, 0),
        (3, 3, 3, 2),
    ] {
        assert_eq!(
            grid_row_to_screen_row(grid_row, total, rows),
            Some(expected),
            "grid row {grid_row} of {rows} in {total}"
        );
    }
}

#[test]
fn grid_row_zero_returns_none_instead_of_aliasing_row_one() {
    // 0 is never a valid live-grid row (grid is `1..=rows`). The
    // previous `saturating_sub(1)` shape silently mapped 0 to the
    // same screen row as 1, hiding off-by-one bugs at every caller.
    assert_eq!(grid_row_to_screen_row(0, 8, 3), None);
    assert_eq!(grid_row_to_screen_row(0, 3, 3), None);
}

#[test]
fn grid_row_then_visible_is_identity_at_bottom() {
    // Pinned to bottom (viewport_top == total - rows): the grid->screen
    // ->viewport round trip yields grid_row - 1, matching the original
    // unscrolled cursor math.
    let (total, rows) = (20u32, 5u32);
    let viewport_top = total - rows; // scroll_offset == 0
    for grid_row in 1..=rows as u16 {
        let abs = grid_row_to_screen_row(grid_row, total, rows).unwrap();
        assert_eq!(
            screen_row_to_visible(abs, viewport_top, rows),
            Some(u32::from(grid_row) - 1)
        );
    }
}

#[test]
fn grid_cursor_scrolled_into_history_is_hidden() {
    // Scrolled up by 4 (viewport_top = total - rows - 4): grid row 1 maps
    // to viewport row 4, still visible; deeper grid rows fall off the
    // bottom and return None instead of painting over scrollback.
    let (total, rows) = (20u32, 5u32);
    let viewport_top = total - rows - 4;
    assert_eq!(
        screen_row_to_visible(
            grid_row_to_screen_row(1, total, rows).unwrap(),
            viewport_top,
            rows
        ),
        Some(4)
    );
    assert_eq!(
        screen_row_to_visible(
            grid_row_to_screen_row(2, total, rows).unwrap(),
            viewport_top,
            rows
        ),
        None
    );
}
