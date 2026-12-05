//! The file shown: its diff drawn in steps, moving between files, folds and selections.

use super::*;

#[test]
fn the_diff_is_drawn_in_steps() {
    let (mut state, mut tickets, first) = reading();
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(vec![edit("a")], 1)),
        None,
        || tickets.issue(),
    );
    assert_eq!(state.shown.as_ref().unwrap().limit, DIFF_ROWS_STEP);
    state.show_more_rows();
    assert_eq!(state.shown.as_ref().unwrap().limit, 2 * DIFF_ROWS_STEP);
    state.show("a");
    assert_eq!(
        state.shown.as_ref().unwrap().limit,
        2 * DIFF_ROWS_STEP,
        "choosing the shown file again keeps how much is drawn"
    );
}

#[test]
fn a_file_reads_as_its_kind_note_and_diff() {
    let (mut state, mut tickets, first) = reading();
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(
            vec![
                file(
                    "new/path",
                    FileChange::Renamed {
                        from: "old/path".into(),
                    },
                    Some("@@ -1 +1 @@\n-a\n+b"),
                ),
                file("bin", FileChange::Removed, None),
            ],
            1,
        )),
        None,
        || tickets.issue(),
    );
    let FilesView::Ready {
        files,
        shown,
        total,
        ..
    } = files_view(Some(&state), Some(2), unmarked)
    else {
        panic!("ready");
    };
    assert_eq!(total, None, "every page in: the listing is the count");
    assert_eq!(files[0].kind, ChangeKind::Renamed);
    assert!(files[0].note.as_deref().unwrap().contains("old/path"));
    assert_eq!(files[1].kind, ChangeKind::Removed);
    assert!(files[0].shown && !files[1].shown);
    assert!(matches!(shown.map(|s| s.diff), Some(FileDiff::Rows(_))));

    let sized = |change, additions, patch: Option<&str>| PrFile {
        path: "x".into(),
        change,
        additions,
        deletions: 0,
        patch: patch.map(str::to_owned),
        blob: None,
    };
    let renamed = || FileChange::Renamed { from: "y".into() };
    // (label, file, diff)
    let cases = [
        (
            "lines but no patch: too large",
            sized(FileChange::Modified, 900, None),
            FileDiff::TooLarge,
        ),
        (
            "no lines and no patch: binary",
            sized(FileChange::Added, 0, None),
            FileDiff::NoLines,
        ),
        (
            "an empty patch: no line changed",
            sized(FileChange::Changed, 0, Some("")),
            FileDiff::NoLines,
        ),
        (
            "a patch with no hunk",
            sized(FileChange::Changed, 0, Some("Binary files differ")),
            FileDiff::NoLines,
        ),
        (
            "a rename without an edit, empty patch",
            sized(renamed(), 0, Some("")),
            FileDiff::MovedOnly,
        ),
        (
            "a rename without an edit, no patch",
            sized(renamed(), 0, None),
            FileDiff::MovedOnly,
        ),
        (
            "a rename with edits too large",
            sized(renamed(), 9, None),
            FileDiff::TooLarge,
        ),
    ];
    for (label, file, diff) in cases {
        assert_eq!(FileDiff::of(&file, Unchanged::Shown), diff, "{label}");
    }
    assert_eq!(files_view(None, None, unmarked), FilesView::Loading);
}

#[test]
fn the_previous_and_next_file_stop_at_either_end() {
    let (mut state, _) = landed(&["a", "b", "c"], "@@ -1 +1 @@\n-x\n+y");
    let shown = |state: &FilesState| state.shown.as_ref().unwrap().path.clone();
    state.show_adjacent(-1);
    assert_eq!(shown(&state), "a", "no file before the first");
    state.show_adjacent(1);
    state.show_adjacent(1);
    assert_eq!(shown(&state), "c");
    state.show_adjacent(1);
    assert_eq!(shown(&state), "c", "none after the last");
}

#[test]
fn folding_unchanged_lines_rebuilds_the_diff_keeping_how_much_is_drawn() {
    let (mut state, _) = landed(&["a"], "@@ -1,3 +1,3 @@\n keep\n-x\n+y\n tail");
    let rows = |state: &FilesState| match &state.shown.as_ref().unwrap().diff {
        FileDiff::Rows(rows) => rows.rows().len(),
        other => panic!("{other:?}"),
    };
    assert_eq!(rows(&state), 5, "header, two unchanged, removed, added");
    state.show_more_rows();
    state.set_unchanged(Unchanged::Folded);
    assert_eq!(rows(&state), 3, "the unchanged lines fold away");
    assert_eq!(state.shown.as_ref().unwrap().limit, 2 * DIFF_ROWS_STEP);
}

#[test]
fn a_reopened_detail_comes_back_to_its_file_and_scrolls_only_to_unchanged_content() {
    let place = |blob: &str| PlaceFile {
        path: "far".into(),
        blob: Some(blob.into()),
    };
    // (label, blob come back to, the page's patch for "far", offset restored)
    let cases = [
        ("the same content", "far@P", "P", Some((0.0, -300.0))),
        ("changed content", "far@P", "Q", None),
    ];
    for (label, blob, patch, offset) in cases {
        let (mut state, mut tickets, first) = reading();
        state.restore_to(&place(blob), (0.0, -300.0));
        let Landed::Next(second, 2) = state.land(
            first,
            1,
            Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n-x\n+y"), 1)),
            None,
            || tickets.issue(),
        ) else {
            panic!("{label}: a full page leads on");
        };
        assert_eq!(
            state.take_restored(),
            None,
            "{label}: not listed yet, still waiting"
        );
        let far = file("far", FileChange::Modified, Some(patch));
        state.land(second, 2, Ok(PrFilesPage::of(vec![far], 2)), None, || {
            tickets.issue()
        });
        let restored = state.take_restored().expect(label);
        assert_eq!(restored.index, PR_FILES_PER_PAGE, "{label}");
        assert_eq!(restored.offset, offset, "{label}");
        assert_eq!(state.take_restored(), None, "{label}: given once");
    }
}

#[test]
fn coming_back_to_a_file_no_longer_listed_shows_the_first_and_gives_up() {
    let (mut state, mut tickets, first) = reading();
    state.restore_to(
        &PlaceFile {
            path: "gone".into(),
            blob: Some("b".into()),
        },
        (0.0, -10.0),
    );
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(vec![edit("a")], 1)),
        None,
        || tickets.issue(),
    );
    assert_eq!(state.take_restored(), None);
    assert_eq!(state.place_file().map(|file| file.path), Some("a".into()));
    assert!(state.restore.is_none(), "reading ended without it");
}

#[test]
fn opening_a_thread_unfolds_its_side_and_reveals_a_distant_line() {
    use super::super::super::view::ThreadTarget;

    let line = DIFF_ROWS_STEP + 7;
    let patch = format!(
        "@@ -1,{line} +1,{line} @@\n-old\n+new\n{}",
        " context\n".repeat(line - 1)
    );
    for mode in [DiffMode::Unified, DiffMode::Split] {
        let (mut state, mut tickets, first) = reading();
        state.land(
            first,
            1,
            Ok(PrFilesPage::of(
                vec![file("a", FileChange::Modified, Some(&patch))],
                1,
            )),
            Some("head"),
            || tickets.issue(),
        );
        state.set_mode(mode);
        state.set_unchanged(Unchanged::Folded);
        let mut target = ThreadTarget {
            path: "a".into(),
            side: Side::New,
            start: line as u32,
            end: line as u32,
            revision: "head".into(),
        };
        state.go_to_lines(target.clone());
        assert_eq!(state.thread_placement(&target), Some(true), "{mode:?}");
        assert_eq!(state.unchanged, Unchanged::Shown);
        let shown = state.shown.as_ref().unwrap();
        assert!(shown.limit > DIFF_ROWS_STEP);
        assert!(shown.start > 0, "the rows before it are not all drawn");
        assert_eq!(shown.limit - shown.start, DIFF_ROWS_STEP, "{mode:?}");
        // The same lines read with the threads at another head name other
        // code here: nothing is selected, and the thread is not placed.
        let elsewhere = ThreadTarget {
            revision: "older".into(),
            ..target.clone()
        };
        state.go_to_lines(elsewhere.clone());
        assert_eq!(state.thread_placement(&elsewhere), Some(false), "{mode:?}");
        assert!(state.selection().is_none(), "{mode:?}");
        target.end += 1;
        state.go_to_lines(target.clone());
        assert_eq!(state.thread_placement(&target), Some(false), "{mode:?}");
        assert!(state.selection().is_none(), "no current line to select");
    }
}

#[test]
fn duplicate_basenames_show_only_the_parents_needed_to_identify_them() {
    let (mut state, mut tickets, first) = reading();
    let paths = [
        "mod.rs",
        "core/src/mod.rs",
        "app/src/mod.rs",
        "tests/mod.rs",
        "app/view.rs",
    ];
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(paths.map(edit).into(), 1)),
        None,
        || tickets.issue(),
    );
    let FilesView::Ready { files, .. } = files_view(Some(&state), None, unmarked) else {
        panic!("ready")
    };
    let parents: Vec<_> = files.iter().map(|row| row.parent.as_deref()).collect();
    assert_eq!(
        parents,
        [
            Some("."),
            Some("core/src"),
            Some("app/src"),
            Some("tests"),
            None
        ]
    );
}

#[test]
fn selection_actions_refer_only_to_the_file_on_screen() {
    let (mut state, mut tickets, first) = reading();
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(vec![edit("a"), edit("b")], 1)),
        Some("head"),
        || tickets.issue(),
    );
    state.select_line(Side::New, 1, false);
    let held = state.selection().unwrap().clone();
    state.show("b");
    assert!(state.selection().is_none());
    assert!(state.selection_code().is_none());
    assert!(state.selection_copy().is_none());
    assert!(!state.selection_current(&held));
    state.show("a");
    assert!(state.selection_current(&held));
}

#[test]
fn a_window_moved_by_a_jump_follows_the_rows_through_a_mode_or_fold_change() {
    use super::super::super::view::ThreadTarget;

    let line = 3 * DIFF_ROWS_STEP;
    // Every line rewritten: split pairs them, halving the row numbers.
    let rewritten = format!(
        "@@ -1,{line} +1,{line} @@\n{}{}",
        "-old\n".repeat(line),
        "+new\n".repeat(line).trim_end()
    );
    // One change after a long context: folding leaves a handful of rows.
    let edited = format!(
        "@@ -1,{line} +1,{line} @@\n{}-old\n+new",
        " context\n".repeat(line - 1)
    );
    // (label, patch, what changes the rows' numbering)
    type Renumber = fn(&mut FilesState);
    let cases: [(&str, &str, Renumber); 2] = [
        ("split", &rewritten, |state| state.set_mode(DiffMode::Split)),
        ("folded", &edited, |state| {
            state.set_unchanged(Unchanged::Folded)
        }),
    ];
    for (label, patch, change) in cases {
        let (mut state, mut tickets, first) = reading();
        state.land(
            first,
            1,
            Ok(PrFilesPage::of(
                vec![file("a", FileChange::Modified, Some(patch))],
                1,
            )),
            Some("head"),
            || tickets.issue(),
        );
        state.go_to_lines(ThreadTarget {
            path: "a".into(),
            side: Side::New,
            start: line as u32,
            end: line as u32,
            revision: "head".into(),
        });
        assert!(state.shown.as_ref().unwrap().start > 0, "{label}: moved");
        change(&mut state);
        let mode = state.mode;
        let shown = state.shown.as_ref().unwrap();
        let FileDiff::Rows(rows) = &shown.diff else {
            panic!("{label}: rows");
        };
        let at = rows
            .row_index(Side::New, line as u32, mode)
            .expect("the selected line is still a row");
        assert!(
            (shown.start..shown.limit).contains(&at),
            "{label}: the selected line is drawn ({}..{} of {}, at {at})",
            shown.start,
            shown.limit,
            shown.diff.row_count(mode)
        );
    }
}
