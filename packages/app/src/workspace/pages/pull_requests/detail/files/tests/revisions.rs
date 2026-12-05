//! Rows pinned to the commit they were read at, and whole files read against a base.

use super::*;

#[test]
fn lines_are_pinned_to_the_commit_their_rows_were_read_at() {
    let (mut state, mut tickets, first) = reading();
    let page = || {
        PrFilesPage::of(
            vec![file("a", FileChange::Modified, Some("@@ -1 +1 @@\n-x\n+y"))],
            1,
        )
    };
    // The pull request was being read too: the files' commit is unknown.
    state.land(first, 1, Ok(page()), None, || tickets.issue());
    state.select_line(Side::New, 1, false);
    assert!(state.selection().is_none(), "no commit to pin it to");
    assert!(
        !state.head_read("abc1234"),
        "an unknown listing takes the head"
    );
    state.select_line(Side::New, 1, false);
    state.select_line(Side::New, 4, true);
    let held = state.selection().unwrap();
    assert_eq!(
        (
            held.path.as_str(),
            held.start,
            held.end,
            held.revision.as_str()
        ),
        ("a", 1, 4, "abc1234")
    );
    assert!(
        !state.head_read("abc1234"),
        "the same head keeps everything"
    );
    assert!(state.selection().is_some());
    assert!(
        state.head_read("def5678"),
        "a moved head asks for the files again"
    );
    assert!(
        state.selection().is_some(),
        "until rows at the new head replace them"
    );

    // The refresh's first page lands at the new head: its rows replace
    // the old, and the lines chosen in the old go with them.
    let again = tickets.issue();
    state.reread(again);
    assert!(
        !state.head_read("def5678"),
        "a first page still out takes the head itself"
    );
    state.land(again, 1, Ok(page()), Some("def5678"), || tickets.issue());
    assert!(state.selection().is_none());
}

#[test]
fn a_refresh_keeps_earlier_rows_under_their_own_commit() {
    let (mut state, mut tickets, first) = reading();
    let files = |paths: &[&str]| {
        paths
            .iter()
            .map(|path| file(path, FileChange::Modified, Some("@@ -1 +1 @@\n-x\n+y")))
            .collect::<Vec<_>>()
    };
    let full = |prefix: &str| {
        (0..PR_FILES_PER_PAGE)
            .map(|n| {
                file(
                    &format!("{prefix}{n}"),
                    FileChange::Modified,
                    Some("@@ -1 +1 @@\n-x\n+y"),
                )
            })
            .collect::<Vec<_>>()
    };
    let Landed::Next(second, 2) = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full("p"), 1)),
        Some("old"),
        || tickets.issue(),
    ) else {
        panic!("a full page leads on");
    };
    state.land(
        second,
        2,
        Ok(PrFilesPage::of(files(&["far"]), 2)),
        Some("old"),
        || tickets.issue(),
    );
    state.show("far");
    let again = tickets.issue();
    state.reread(again);
    // The new first page does not list the chosen file: its rows stay up,
    // still pinned to the commit they were read at.
    state.land(
        again,
        1,
        Ok(PrFilesPage::of(full("q"), 1)),
        Some("new"),
        || tickets.issue(),
    );
    state.select_line(Side::New, 1, false);
    assert_eq!(state.selection().unwrap().revision, "old");
}

#[test]
fn a_file_read_whole_lands_only_on_the_listing_it_was_read_for() {
    let big = || PrFile {
        additions: 9_000,
        ..file("big", FileChange::Modified, None)
    };
    let (mut state, mut tickets, first) = reading();
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(vec![big()], 1)),
        Some("h1"),
        || tickets.issue(),
    );
    let read = tickets.issue();
    assert_eq!(
        state
            .begin_recover(read)
            .map(|start| (start.path, start.head)),
        Some(("big".into(), "h1".into()))
    );
    // A refresh lists the files again at a new head before the read lands.
    let again = tickets.issue();
    state.reread(again);
    state.land(
        again,
        1,
        Ok(PrFilesPage::of(vec![big()], 1)),
        Some("h2"),
        || tickets.issue(),
    );
    assert!(!state.land_recovered(read, Ok(recovered())));
    assert_eq!(
        state.shown.as_ref().unwrap().diff,
        FileDiff::TooLarge,
        "not on code read at h1"
    );

    let read = tickets.issue();
    state.begin_recover(read);
    assert!(
        state.begin_recover(tickets.issue()).is_none(),
        "one at a time"
    );
    assert!(state.land_recovered(read, Ok(recovered())));
    assert!(matches!(
        state.shown.as_ref().unwrap().diff,
        FileDiff::Rows(_)
    ));
    assert_eq!(
        state.merge_base,
        Some(("h2".into(), "base".into())),
        "kept for the listing's other files"
    );
}

#[test]
fn whole_file_read_retries_only_transient_failures_at_the_same_revision() {
    let (mut state, mut tickets, first) = reading();
    let listing = || {
        PrFilesPage::of(
            ["binary", "large", "network"]
                .map(|path| file(path, FileChange::Modified, None))
                .into(),
            1,
        )
    };
    state.land(first, 1, Ok(listing()), Some("head"), || tickets.issue());
    let cases = [
        ("binary", RecoverFailure::Binary),
        ("large", RecoverFailure::TooLarge),
        (
            "network",
            RecoverFailure::Failed("temporarily unavailable".into()),
        ),
    ];
    for (path, failure) in &cases {
        state.show(path);
        let read = tickets.issue();
        assert!(state.begin_recover(read).is_some(), "{path}");
        assert!(state.land_recovered(read, Err(failure.clone())), "{path}");
    }
    for (path, failure) in &cases {
        state.show(path);
        assert_eq!(
            state.recovery_view(state.shown.as_ref().unwrap()),
            Some(RecoveryView::Failed(failure.clone())),
            "{path}"
        );
        assert_eq!(
            state.begin_recover(tickets.issue()).is_some(),
            *path == "network",
            "{path}"
        );
    }
    let refresh = tickets.issue();
    state.reread(refresh);
    state.land(refresh, 1, Ok(listing()), Some("another head"), || {
        tickets.issue()
    });
    state.show("binary");
    assert!(state.begin_recover(tickets.issue()).is_some());
}

#[test]
fn a_moved_base_lets_go_of_what_was_read_against_the_old_one() {
    let (mut state, mut tickets, first) = reading();
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(vec![edit("a")], 1)),
        Some("head"),
        || tickets.issue(),
    );
    assert!(!state.base_read("main"), "the first base read is taken");
    state.merge_base = Some(("head".into(), "mb".into()));
    state
        .recovery_failures
        .insert("a".into(), ("head".into(), RecoverFailure::Binary));
    assert!(!state.base_read("main"), "the same base keeps it");
    assert!(state.merge_base.is_some());
    assert!(
        state.base_read("release"),
        "another base reads the files again"
    );
    assert!(state.merge_base.is_none());
    assert!(state.recovery_failures.is_empty());
}
