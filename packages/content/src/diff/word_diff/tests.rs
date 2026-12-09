use super::*;

#[test]
fn identical_strings_no_changes() {
    let (old, new) = compute_word_diff("hello", "hello");
    assert!(old.is_empty());
    assert!(new.is_empty());
}

#[test]
fn fully_different_strings() {
    let (old, new) = compute_word_diff("aaa", "bbb");
    assert_eq!(old.len(), 1);
    assert_eq!(old[0].start, 0);
    assert_eq!(old[0].end, 3);
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].start, 0);
    assert_eq!(new[0].end, 3);
}

#[test]
fn prefix_change() {
    // "foo_bar" → "baz_bar" — prefix "foo" replaced by "baz"
    let (old, new) = compute_word_diff("foo_bar", "baz_bar");
    assert!(!old.is_empty());
    // Both "foo" in old and "baz" in new should be in the change ranges.
    let old_text: &str = &"foo_bar"[old[0].start..old[0].end];
    let new_text: &str = &"baz_bar"[new[0].start..new[0].end];
    assert!(old_text.contains('f') || old_text.contains('o'));
    assert!(new_text.contains('b') || new_text.contains('a'));
}

#[test]
fn apply_word_diff_marks_adjacent_pair() {
    use crate::diff::parse_diff_hunks;
    let diff = "@@ -1,2 +1,2 @@\n-foo_old\n+foo_new\n";
    let mut hunks = parse_diff_hunks(diff);
    apply_word_diff(&mut hunks);
    let removed = &hunks[0].lines[0];
    let added = &hunks[0].lines[1];
    let has_any = match (removed, added) {
        (
            DiffLine::Removed {
                word_changes: r, ..
            },
            DiffLine::Added {
                word_changes: a, ..
            },
        ) => !r.is_empty() || !a.is_empty(),
        _ => false,
    };
    assert!(has_any, "expected word changes on the Removed/Added pair");
}

#[test]
fn apply_word_diff_skips_non_adjacent() {
    use crate::diff::parse_diff_hunks;
    // Context line between Removed and Added — no pairing.
    let diff = "@@ -1,3 +1,3 @@\n-foo\n ctx\n+bar\n";
    let mut hunks = parse_diff_hunks(diff);
    apply_word_diff(&mut hunks);
    let removed = &hunks[0].lines[0];
    match removed {
        DiffLine::Removed { word_changes, .. } => {
            assert!(
                word_changes.is_empty(),
                "non-adjacent pair should not be word-diffed"
            );
        }
        _ => panic!("expected Removed"),
    }
}

// ---- Multi-line block pairing ----

#[test]
fn apply_word_diff_pairs_multi_line_block_correctly() {
    use crate::diff::parse_diff_hunks;
    // 2 removed + 2 added: removed[0]↔added[0], removed[1]↔added[1].
    // A naive scan could mis-pair removed[1]↔added[0] instead.
    let diff =
        "@@ -1,2 +1,2 @@\n-fn foo(x: i32)\n-fn bar(a: i32)\n+fn foo(y: i32)\n+fn bar(b: i32)\n";
    let mut hunks = parse_diff_hunks(diff);
    apply_word_diff(&mut hunks);

    // removed[0] = "fn foo(x: i32)" — only "x" should be highlighted.
    // removed[1] = "fn bar(a: i32)" — only "a" should be highlighted.
    let (r0_changes, r1_changes, a0_changes, a1_changes) = match (
        &hunks[0].lines[0],
        &hunks[0].lines[1],
        &hunks[0].lines[2],
        &hunks[0].lines[3],
    ) {
        (
            DiffLine::Removed {
                word_changes: r0, ..
            },
            DiffLine::Removed {
                word_changes: r1, ..
            },
            DiffLine::Added {
                word_changes: a0, ..
            },
            DiffLine::Added {
                word_changes: a1, ..
            },
        ) => (r0, r1, a0, a1),
        _ => panic!("unexpected line types"),
    };

    // Both removed lines and both added lines must have word changes.
    assert!(
        !r0_changes.is_empty(),
        "removed[0] should have word changes"
    );
    assert!(
        !r1_changes.is_empty(),
        "removed[1] should have word changes"
    );
    assert!(!a0_changes.is_empty(), "added[0] should have word changes");
    assert!(!a1_changes.is_empty(), "added[1] should have word changes");

    // Verify correct pairing: removed[0] ("x") pairs with added[0] ("y"),
    // not with added[1] ("b"). Check by confirming the highlighted byte
    // range on removed[0] covers only "x" (byte 7 in "fn foo(x: i32)").
    let old0 = "fn foo(x: i32)";
    let highlighted: &str = &old0[r0_changes[0].start..r0_changes[0].end];
    assert!(
        highlighted.contains('x'),
        "removed[0] highlight should cover 'x', got {:?}",
        highlighted
    );
}

#[test]
fn apply_word_diff_pairs_unequal_block_by_position() {
    use crate::diff::parse_diff_hunks;
    // 2 removed + 1 added — N≠M. The first min(N,M)=1 line pair is
    // word-diffed positionally; the surplus removed line is left plain.
    let diff = "@@ -1,2 +1,1 @@\n-foo\n-bar\n+baz\n";
    let mut hunks = parse_diff_hunks(diff);
    apply_word_diff(&mut hunks);

    let (r0, r1, a0) = match (&hunks[0].lines[0], &hunks[0].lines[1], &hunks[0].lines[2]) {
        (
            DiffLine::Removed {
                word_changes: r0, ..
            },
            DiffLine::Removed {
                word_changes: r1, ..
            },
            DiffLine::Added {
                word_changes: a0, ..
            },
        ) => (r0, r1, a0),
        _ => panic!("unexpected line types"),
    };

    // removed[0]↔added[0] paired and word-diffed (fully different).
    assert!(!r0.is_empty(), "paired removed line should be word-diffed");
    assert!(!a0.is_empty(), "paired added line should be word-diffed");
    // The surplus removed line (no counterpart) stays plain.
    assert!(
        r1.is_empty(),
        "unpaired surplus line should not be word-diffed"
    );
}

#[test]
fn apply_word_diff_pairs_unequal_block_added_surplus() {
    use crate::diff::parse_diff_hunks;
    // 1 removed + 2 added — surplus on the added side this time.
    let diff = "@@ -1,1 +1,2 @@\n-foo\n+baz\n+qux\n";
    let mut hunks = parse_diff_hunks(diff);
    apply_word_diff(&mut hunks);

    let (r0, a0, a1) = match (&hunks[0].lines[0], &hunks[0].lines[1], &hunks[0].lines[2]) {
        (
            DiffLine::Removed {
                word_changes: r0, ..
            },
            DiffLine::Added {
                word_changes: a0, ..
            },
            DiffLine::Added {
                word_changes: a1, ..
            },
        ) => (r0, a0, a1),
        _ => panic!("unexpected line types"),
    };

    assert!(!r0.is_empty(), "paired removed line should be word-diffed");
    assert!(!a0.is_empty(), "paired added line should be word-diffed");
    assert!(
        a1.is_empty(),
        "unpaired surplus added line should not be word-diffed"
    );
}

#[test]
fn apply_word_diff_skips_long_lines() {
    use crate::diff::parse_diff_hunks;
    let long = "x".repeat(WORD_DIFF_LINE_LIMIT + 1);
    let diff = format!("@@ -1,2 +1,2 @@\n-{long}\n+{long}z\n");
    let mut hunks = parse_diff_hunks(&diff);
    apply_word_diff(&mut hunks);

    for line in &hunks[0].lines {
        match line {
            DiffLine::Removed { word_changes, .. } | DiffLine::Added { word_changes, .. } => {
                assert!(
                    word_changes.is_empty(),
                    "lines over the length limit should not be word-diffed"
                );
            }
            _ => {}
        }
    }
}
