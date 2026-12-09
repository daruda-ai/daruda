use crate::workspace::main_area::file_view_pane::markdown_viewer::parse_markdown;
use crate::workspace::main_area::file_view_pane::{
    FileViewMode, PaneFileContent, PaneFileView, SelectionDrag, VisualRow, VisualRowKind,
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

fn markdown_viewer(markdown: &str) -> PaneFileView {
    PaneFileView {
        origin: crate::workspace::main_area::file_view_pane::FileOrigin::Lane,
        path: "test.md".into(),
        source: crate::workspace::main_area::file_view_pane::DiffSource::WorkingTree,
        live_status: None,
        content: PaneFileContent::LoadedMarkdown {
            blocks: parse_markdown(markdown),
            raw_rows: Vec::new(),
            total_count: markdown.lines().count(),
            byte_truncated: false,
        },
        view_mode: FileViewMode::Preview,
        hide_unchanged: false,
        selection_drag: SelectionDrag::None,
        search: None,
        pending_scroll_line: None,
    }
}

#[test]
fn search_lifecycle_and_query_editing() {
    let mut fv = raw_viewer(&["alpha", "beta"]);
    assert!(fv.search.is_none());
    fv.search_open();
    assert!(fv.search.is_some());
    fv.search_close();
    assert!(fv.search.is_none());

    let mut fv = diff_viewer(&["hello world", "foo bar"]);
    fv.search_open();
    fv.search_update_query("hello");
    {
        let s = fv.search.as_ref().unwrap();
        assert_eq!(s.query, "hello");
        assert!(!s.matches.is_empty());
    }
    fv.search_update_query("");
    let s = fv.search.as_ref().unwrap();
    assert_eq!(s.query, "");
    assert!(s.matches.is_empty());
    assert!(s.focused.is_none());
    // Panel remains open after clearing the query.
    assert!(fv.search.is_some());

    let mut fv = raw_viewer(&["hello world", "foo bar"]);
    fv.search_open();
    fv.search_update_query("he");
    assert_eq!(fv.search.as_ref().unwrap().query, "he");
    fv.search_update_query("h");
    assert_eq!(fv.search.as_ref().unwrap().query, "h");
}

#[test]
fn search_matching_cases() {
    let mut fv = diff_viewer(&["hello world", "nothing here", "hello again"]);
    fv.search_open();
    fv.search_update_query("hello");
    let s = fv.search.as_ref().unwrap();
    // rows 0 and 2 contain "hello"; row 1 does not
    assert_eq!(s.matches, vec![0, 2]);
    assert_eq!(s.focused, Some(0));

    let mut fv = raw_viewer(&["alpha", "beta"]);
    fv.search_open();
    fv.search_update_query("zzz");
    let s = fv.search.as_ref().unwrap();
    assert!(s.matches.is_empty());
    assert!(s.focused.is_none());

    let mut fv = diff_viewer(&["Hello", "world", "HELLO"]);
    fv.search_open();
    fv.search_update_query("hello");
    let s = fv.search.as_ref().unwrap();
    assert_eq!(s.matches, vec![0, 2]);

    let mut fv = diff_viewer(&["hello", "world"]);
    fv.search_open();
    fv.search_update_query("hello");
    assert_eq!(fv.search.as_ref().unwrap().matches, vec![0]);
    fv.search_update_query("");
    assert!(fv.search.as_ref().unwrap().matches.is_empty());
    assert!(fv.search.as_ref().unwrap().focused.is_none());

    let mut fv = markdown_viewer("[**nested searchable**](https://example.com)");
    fv.search_open();
    fv.search_update_query("nested searchable");
    assert_eq!(fv.search.as_ref().unwrap().matches, vec![0]);
}

#[test]
fn search_focus_navigation_cases() {
    let mut fv = diff_viewer(&["aaa", "bbb", "aaa", "aaa"]);
    fv.search_open();
    fv.search_update_query("a");
    // matches: [0, 2, 3], focused = Some(0)
    fv.search_next_match();
    assert_eq!(fv.search.as_ref().unwrap().focused, Some(1));
    fv.search_next_match();
    assert_eq!(fv.search.as_ref().unwrap().focused, Some(2));
    fv.search_next_match(); // wraps
    assert_eq!(fv.search.as_ref().unwrap().focused, Some(0));
    fv.search_prev_match();
    assert_eq!(fv.search.as_ref().unwrap().focused, Some(2));

    let mut fv = diff_viewer(&["aaa", "bbb", "aaa"]);
    fv.search_open();
    fv.search_update_query("a");
    // matches = [0, 2], focused = Some(0) → row 0
    assert_eq!(fv.search_focused_row(), Some(0));
    fv.search_next_match();
    // focused = Some(1) → row 2
    assert_eq!(fv.search_focused_row(), Some(2));
}
