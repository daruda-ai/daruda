use super::*;
use std::path::PathBuf;

fn diff(path: &str, old: Option<&str>, new: &str) -> DiffView {
    DiffView {
        path: PathBuf::from(path),
        old_text: old.map(str::to_string),
        new_text: new.to_string(),
    }
}

fn more(n: usize) -> String {
    format!("({n} more)")
}

#[test]
fn an_edit_shows_only_the_lines_it_changes_under_the_file_name() {
    let preview = diff_preview(
        &[diff("/repo/src/x.rs", Some("a\nb\nc\n"), "a\nB\nc\n")],
        more,
    );
    assert_eq!(preview.as_deref(), Some("x.rs\n- b\n+ B"));
}

#[test]
fn a_new_file_is_all_additions() {
    let preview = diff_preview(&[diff("new.txt", None, "one\ntwo\n")], more);
    assert_eq!(preview.as_deref(), Some("new.txt\n+ one\n+ two"));
}

#[test]
fn a_change_that_changes_nothing_has_no_preview() {
    assert_eq!(
        diff_preview(&[diff("same.rs", Some("a\n"), "a\n")], more),
        None
    );
    assert_eq!(diff_preview(&[], more), None);
}

#[test]
fn a_large_change_stops_at_the_budget_and_says_how_much_is_left() {
    let new: String = (0..40).map(|i| format!("line {i}\n")).collect();
    let preview = diff_preview(&[diff("big.rs", None, &new)], more).unwrap();
    assert_eq!(
        preview.lines().filter(|l| l.starts_with('+')).count(),
        PREVIEW_LINES
    );
    assert!(preview.ends_with(&more(40 - PREVIEW_LINES)), "{preview}");
}

#[test]
fn a_long_line_is_clipped() {
    let long = "x".repeat(500);
    let preview = diff_preview(&[diff("min.js", None, &long)], more).unwrap();
    let line = preview.lines().nth(1).unwrap();
    assert_eq!(line.chars().count(), LINE_CHARS + 1);
    assert!(line.ends_with('…'));
}

#[test]
fn each_file_is_named_once_above_its_lines() {
    let preview = diff_preview(
        &[diff("a.rs", None, "1\n"), diff("b.rs", Some("2\n"), "")],
        more,
    );
    assert_eq!(preview.as_deref(), Some("a.rs\n+ 1\nb.rs\n- 2"));
}

#[test]
fn administrative_text_is_literal_when_the_tail_is_markdown() {
    assert_eq!(
        escape_markdown_text("Edit a_b.rs\nrm -rf *.log"),
        "Edit a\\_b\\.rs\nrm \\-rf \\*\\.log"
    );
}

#[test]
fn a_backtick_run_in_content_cannot_close_the_diff_block() {
    let block = fenced_diff("x.rs\n+ ```");
    assert!(block.starts_with("````diff\n"), "{block}");
    assert!(block.ends_with("\n````"), "{block}");
}
