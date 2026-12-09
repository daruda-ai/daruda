use super::{BlockPress, CharPos, CharSelection, SelectionDrag};
use crate::workspace::main_area::file_view_pane::{
    FileViewMode, PaneFileContent, PaneFileView, VisualRow, VisualRowKind,
};

fn raw_viewer(_contents: &[&str]) -> PaneFileView {
    PaneFileView {
        origin: crate::workspace::main_area::file_view_pane::FileOrigin::Lane,
        path: "test.txt".into(),
        source: crate::workspace::main_area::file_view_pane::DiffSource::WorkingTree,
        live_status: None,
        content: PaneFileContent::LoadedRaw { truncated: false },
        view_mode: FileViewMode::Raw,
        hide_unchanged: false,
        selection_drag: SelectionDrag::None,
        search: None,
        pending_scroll_line: None,
    }
}

fn diff_viewer(contents: &[&str]) -> PaneFileView {
    let rows_all: Vec<VisualRow> = contents
        .iter()
        .enumerate()
        .map(|(i, s)| VisualRow {
            kind: VisualRowKind::Context,
            line_no_left: (i + 1).to_string(),
            line_no_right: (i + 1).to_string(),
            content: s.to_string(),
            header_context: String::new(),
            spans: Vec::new(),
            word_changes: Vec::new(),
        })
        .collect();
    PaneFileView {
        origin: crate::workspace::main_area::file_view_pane::FileOrigin::Lane,
        path: "test.diff".into(),
        source: crate::workspace::main_area::file_view_pane::DiffSource::WorkingTree,
        live_status: None,
        content: PaneFileContent::LoadedDiff {
            rows_all,
            rows_no_ctx: Vec::new(),
            added: 0,
            removed: 0,
        },
        view_mode: FileViewMode::Changes,
        hide_unchanged: false,
        selection_drag: SelectionDrag::None,
        search: None,
        pending_scroll_line: None,
    }
}

// ------------------------------------------------------------
// Mouse-down / mouse-drag state transitions
// ------------------------------------------------------------

#[test]
fn mouse_down_clears_anchor_and_starts_drag() {
    let mut fv = raw_viewer(&["hello world"]);
    fv.handle_mouse_down(CharPos { row: 0, byte: 5 }, false);
    assert_eq!(
        fv.selection_drag.anchor(),
        Some(CharPos { row: 0, byte: 5 })
    );
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::InProgress(CharSelection {
            anchor: CharPos { row: 0, byte: 5 },
            active: CharPos { row: 0, byte: 5 },
        })
    );
    assert!(fv.selection_drag.is_in_progress());
}

#[test]
fn shift_click_extends_selection_from_retained_anchor() {
    let mut fv = raw_viewer(&["hello world"]);
    // Prime: click at (0, 0), drag to (0, 5), then release so the anchor at
    // (0, 0) is retained in a `Complete` state. This lets us observe
    // shift-click extending from that retained anchor.
    fv.handle_mouse_down(CharPos { row: 0, byte: 0 }, false);
    fv.handle_mouse_drag(CharPos { row: 0, byte: 5 }, true, true);
    fv.handle_mouse_drag(CharPos { row: 0, byte: 5 }, false, true);

    fv.handle_mouse_down(CharPos { row: 0, byte: 10 }, true);

    assert_eq!(
        fv.selection_drag.anchor(),
        Some(CharPos { row: 0, byte: 0 }),
        "shift-click extends from the retained anchor"
    );
    assert_eq!(
        fv.selection_drag.char_selection().map(|s| s.active),
        Some(CharPos { row: 0, byte: 10 })
    );
    assert!(
        !fv.selection_drag.is_in_progress(),
        "shift-click settles immediately and does not start a drag"
    );
}

#[test]
fn drag_release_settles_to_complete() {
    let mut fv = raw_viewer(&["hello world"]);
    fv.handle_mouse_down(CharPos { row: 0, byte: 3 }, false);
    // Extend the active end while the button is held.
    fv.handle_mouse_drag(CharPos { row: 0, byte: 7 }, true, true);
    // Button released — settle at the last confirmed end.
    let changed = fv.handle_mouse_drag(CharPos { row: 0, byte: 7 }, false, true);
    assert!(changed, "releasing must report state changed");
    assert!(!fv.selection_drag.is_in_progress());
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::Complete(CharSelection {
            anchor: CharPos { row: 0, byte: 3 },
            active: CharPos { row: 0, byte: 7 },
        })
    );
}

#[test]
fn release_uses_last_confirmed_position_not_release_event() {
    let mut fv = raw_viewer(&["hello world"]);
    fv.handle_mouse_down(CharPos { row: 0, byte: 1 }, false);
    // Confirmed drag end while the button is held: byte 5.
    fv.handle_mouse_drag(CharPos { row: 0, byte: 5 }, true, true);
    // A lazy release-move reports byte 9 — it must NOT be adopted.
    fv.handle_mouse_drag(CharPos { row: 0, byte: 9 }, false, true);
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::Complete(CharSelection {
            anchor: CharPos { row: 0, byte: 1 },
            active: CharPos { row: 0, byte: 5 },
        }),
        "release settles to the last in-hitbox position, not the release-move byte"
    );
}

#[test]
fn plain_click_without_drag_clears_to_none() {
    let mut fv = raw_viewer(&["hello world"]);
    fv.handle_mouse_down(CharPos { row: 0, byte: 3 }, false);
    // Release-move at a different byte with no intervening pressed drag:
    // the click never produced a confirmed range, so no selection remains.
    fv.handle_mouse_drag(CharPos { row: 0, byte: 8 }, false, true);
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::None,
        "a click with no confirmed drag leaves no selection"
    );
}

#[test]
fn drag_outside_hitbox_does_not_update_selection() {
    let mut fv = raw_viewer(&["hello world"]);
    fv.handle_mouse_down(CharPos { row: 0, byte: 3 }, false);
    let baseline = fv.selection_drag.clone();

    // drag while not hovered.
    let changed = fv.handle_mouse_drag(CharPos { row: 0, byte: 50 }, true, false);
    assert!(!changed, "out-of-hitbox drag must not change state");
    assert_eq!(fv.selection_drag, baseline, "selection unchanged");
    assert!(
        fv.selection_drag.is_in_progress(),
        "drag still in progress while button held"
    );
}

// ------------------------------------------------------------
// select_all / end_selection_drag / block-level selection
// ------------------------------------------------------------

#[test]
fn select_all_spans_all_visible_rows() {
    let mut fv = diff_viewer(&["a", "b", "c"]);
    assert!(fv.select_all(), "select-all reports a change");
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::Complete(CharSelection {
            anchor: CharPos { row: 0, byte: 0 },
            active: CharPos {
                row: 2,
                byte: usize::MAX,
            },
        })
    );
}

#[test]
fn select_all_noop_when_no_rows() {
    let mut fv = diff_viewer(&[]);
    assert!(!fv.select_all(), "no rows → no change");
    assert_eq!(fv.selection_drag, SelectionDrag::None);
}

#[test]
fn end_selection_drag_settles_nonempty_to_complete() {
    let mut fv = raw_viewer(&["hello world"]);
    fv.handle_mouse_down(CharPos { row: 0, byte: 0 }, false);
    fv.handle_mouse_drag(CharPos { row: 0, byte: 5 }, true, true);
    assert!(fv.selection_drag.is_in_progress());

    assert!(fv.end_selection_drag(), "settling reports a change");
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::Complete(CharSelection {
            anchor: CharPos { row: 0, byte: 0 },
            active: CharPos { row: 0, byte: 5 },
        })
    );
}

#[test]
fn end_selection_drag_empty_becomes_none() {
    let mut fv = raw_viewer(&["hello world"]);
    // mouse-down at a single point → in-progress but zero-width.
    fv.handle_mouse_down(CharPos { row: 0, byte: 3 }, false);
    assert!(fv.end_selection_drag());
    assert_eq!(fv.selection_drag, SelectionDrag::None);
}

#[test]
fn end_selection_drag_noop_when_not_in_progress() {
    let mut fv = raw_viewer(&["hello world"]);
    assert!(!fv.end_selection_drag(), "no drag in progress → no change");
    assert_eq!(fv.selection_drag, SelectionDrag::None);
}

#[test]
fn block_mouse_down_starts_in_progress() {
    let mut fv = raw_viewer(&["x"]);
    fv.handle_block_mouse_down(2, false);
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::InProgress(CharSelection {
            anchor: CharPos { row: 2, byte: 0 },
            active: CharPos { row: 2, byte: 0 },
        })
    );
}

#[test]
fn block_mouse_down_shift_extends_to_complete() {
    let mut fv = raw_viewer(&["x"]);
    // Prime an anchor at block 1.
    fv.handle_block_mouse_down(1, false);
    // Shift+click block 4 extends from the retained anchor and completes.
    fv.handle_block_mouse_down(4, true);
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::Complete(CharSelection {
            anchor: CharPos { row: 1, byte: 0 },
            active: CharPos { row: 4, byte: 0 },
        })
    );
}

#[test]
fn block_mouse_move_updates_active_while_pressed() {
    let mut fv = raw_viewer(&["x"]);
    fv.handle_block_mouse_down(0, false);
    assert!(fv.handle_block_mouse_move(3, true));
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::InProgress(CharSelection {
            anchor: CharPos { row: 0, byte: 0 },
            active: CharPos { row: 3, byte: 0 },
        })
    );
}

#[test]
fn block_mouse_move_settles_when_button_released() {
    let mut fv = raw_viewer(&["x"]);
    fv.handle_block_mouse_down(0, false);
    fv.handle_block_mouse_move(3, true);
    // Button no longer held → settle to Complete.
    assert!(fv.handle_block_mouse_move(3, false));
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::Complete(CharSelection {
            anchor: CharPos { row: 0, byte: 0 },
            active: CharPos { row: 3, byte: 0 },
        })
    );
}

#[test]
fn block_mouse_move_noop_when_not_in_progress() {
    let mut fv = raw_viewer(&["x"]);
    assert!(!fv.handle_block_mouse_move(2, true));
    assert_eq!(fv.selection_drag, SelectionDrag::None);
}

#[test]
fn markdown_block_release_commits_the_queued_press() {
    // (pending press, released over, resulting drag, label)
    let rows = [
        (
            Some(BlockPress {
                block_idx: 1,
                shift: false,
            }),
            4,
            SelectionDrag::Complete(CharSelection {
                anchor: CharPos { row: 1, byte: 0 },
                active: CharPos { row: 4, byte: 0 },
            }),
            "press released over another block selects the span",
        ),
        (
            Some(BlockPress {
                block_idx: 2,
                shift: false,
            }),
            2,
            SelectionDrag::None,
            "press released on its own block is a plain click",
        ),
        (
            None,
            3,
            SelectionDrag::None,
            "nothing queued, nothing selected",
        ),
    ];
    for (pending, released_over, expected, label) in rows {
        let mut fv = raw_viewer(&["x"]);
        fv.markdown_block_drag_release(pending, released_over);
        assert_eq!(fv.selection_drag, expected, "{label}");
    }
}

#[test]
fn markdown_block_move_commits_a_press_left_behind() {
    let mut fv = raw_viewer(&["x"]);
    assert!(fv.markdown_block_drag_move(
        Some(BlockPress {
            block_idx: 0,
            shift: false
        }),
        3,
        true
    ));
    assert_eq!(
        fv.selection_drag,
        SelectionDrag::InProgress(CharSelection {
            anchor: CharPos { row: 0, byte: 0 },
            active: CharPos { row: 3, byte: 0 },
        })
    );
}
