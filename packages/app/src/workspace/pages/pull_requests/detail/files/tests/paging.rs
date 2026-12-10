//! The listing read a page at a time: budgets, failures, refreshes.

use super::*;

#[test]
fn pages_are_read_in_turn_until_the_last() {
    let (mut state, mut tickets, first) = reading();
    let landed = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n+x"), 1)),
        None,
        || tickets.issue(),
    );
    let Landed::Next(second, 2) = landed else {
        panic!("a full page leads to the next: {landed:?}");
    };
    assert_eq!(state.len(), 100);
    assert!(!state.complete());
    assert_eq!(
        state.land(
            first,
            1,
            Ok(PrFilesPage::of(vec![edit("late")], 1)),
            None,
            || { tickets.issue() }
        ),
        Landed::Stale,
        "an answer already taken is not taken twice"
    );
    let landed = state.land(
        second,
        2,
        Ok(PrFilesPage::of(vec![edit("last")], 2)),
        None,
        || tickets.issue(),
    );
    assert_eq!(landed, Landed::Settled);
    assert_eq!(state.len(), 101);
    assert!(state.complete());
    assert_eq!(
        state.shown.as_ref().unwrap().path,
        "f0",
        "the first file is shown"
    );
}

#[test]
fn reading_pauses_at_the_budget_and_resumes_on_request() {
    let (mut state, mut tickets, first) = reading();
    let big = format!(
        "@@ -1 +1 @@\n+{}",
        "x".repeat(AUTO_READ_BYTES / PR_FILES_PER_PAGE)
    );
    let landed = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, &big), 1)),
        None,
        || tickets.issue(),
    );
    assert_eq!(
        landed,
        Landed::Settled,
        "the budget is spent: no page follows on its own"
    );
    let FilesView::Ready { more, .. } = files_view(Some(&state), Some(300), unmarked) else {
        panic!("ready");
    };
    assert_eq!(more, FilesMore::Paused);
    let ticket = tickets.issue();
    assert_eq!(state.resume(ticket), Some(2), "asked, it reads on");
    assert_eq!(state.resume(tickets.issue()), None, "not twice at once");
}

#[test]
fn a_failed_page_keeps_what_came_before_and_is_tried_again() {
    let (mut state, mut tickets, first) = reading();
    let Landed::Next(second, 2) = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n+x"), 1)),
        None,
        || tickets.issue(),
    ) else {
        panic!("next");
    };
    state.land(second, 2, Err("HTTP 502".into()), None, || tickets.issue());
    let FilesView::Ready { files, more, .. } = files_view(Some(&state), None, unmarked) else {
        panic!("what came before stays listed");
    };
    assert_eq!(files.len(), 100);
    assert_eq!(more, FilesMore::Failed("HTTP 502".into()));
    assert!(
        !state.wants_read(),
        "a listing is up: the tab does not start over"
    );
    assert_eq!(
        state.resume(tickets.issue()),
        Some(2),
        "the failed page is read again"
    );

    let (mut empty, mut tickets, first) = reading();
    empty.land(first, 1, Err("HTTP 502".into()), None, || tickets.issue());
    assert_eq!(
        files_view(Some(&empty), None, unmarked),
        FilesView::Failed("HTTP 502".into())
    );
    assert!(
        empty.wants_read(),
        "nothing listed: shown again, it reads again"
    );
}

#[test]
fn a_reread_keeps_the_listing_and_choice_until_its_first_page() {
    let (mut state, mut tickets, first) = reading();
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(vec![edit("a"), edit("b")], 1)),
        None,
        || tickets.issue(),
    );
    state.show("b");
    let again = tickets.issue();
    state.reread(again);
    assert_eq!(state.len(), 2, "still listed while read again");
    assert!(!state.complete());
    state.land(
        again,
        1,
        Ok(PrFilesPage::of(vec![edit("b"), edit("c")], 1)),
        None,
        || tickets.issue(),
    );
    let paths: Vec<&str> = state
        .listing
        .files()
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(paths, ["b", "c"], "replaced, not appended");
    assert_eq!(state.shown.as_ref().unwrap().path, "b", "the choice stays");
}

#[test]
fn a_later_page_keeps_the_shown_diff_and_how_much_is_drawn() {
    let (mut state, mut tickets, first) = reading();
    let Landed::Next(second, 2) = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n+x"), 1)),
        None,
        || tickets.issue(),
    ) else {
        panic!("next");
    };
    state.show_more_rows();
    let rows = state.shown.as_ref().unwrap().diff.clone();
    state.land(
        second,
        2,
        Ok(PrFilesPage::of(vec![edit("z")], 2)),
        None,
        || tickets.issue(),
    );
    let shown = state.shown.as_ref().unwrap();
    assert_eq!(
        shown.limit,
        2 * DIFF_ROWS_STEP,
        "show more survives a page landing"
    );
    assert_eq!(shown.diff, rows, "and the rows are not rebuilt");
}

#[test]
fn a_refresh_keeps_a_choice_beyond_its_first_page() {
    let (mut state, mut tickets, first) = reading();
    let Landed::Next(second, 2) = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n+x"), 1)),
        None,
        || tickets.issue(),
    ) else {
        panic!("next");
    };
    state.land(
        second,
        2,
        Ok(PrFilesPage::of(vec![edit("far")], 2)),
        None,
        || tickets.issue(),
    );
    state.show("far");
    state.show_more_rows();

    let again = tickets.issue();
    state.reread(again);
    let Landed::Next(again2, 2) = state.land(
        again,
        1,
        Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n+x"), 1)),
        None,
        || tickets.issue(),
    ) else {
        panic!("next");
    };
    assert_eq!(
        state.chosen.as_deref(),
        Some("far"),
        "kept while its page is still to come"
    );
    assert_eq!(
        state.shown.as_ref().unwrap().path,
        "far",
        "its last rows stay up meanwhile"
    );
    state.land(
        again2,
        2,
        Ok(PrFilesPage::of(vec![edit("far")], 2)),
        None,
        || tickets.issue(),
    );
    let shown = state.shown.as_ref().unwrap();
    assert_eq!(shown.path, "far");
    assert_eq!(shown.limit, 2 * DIFF_ROWS_STEP);

    let last = tickets.issue();
    state.reread(last);
    state.land(
        last,
        1,
        Ok(PrFilesPage::of(vec![edit("only")], 1)),
        None,
        || tickets.issue(),
    );
    assert_eq!(
        state.shown.as_ref().unwrap().path,
        "only",
        "a choice gone once every page is in gives way to the first file"
    );
}

#[test]
fn reading_the_rest_reads_every_remaining_page() {
    let (mut state, mut tickets, first) = reading();
    let big = format!(
        "@@ -1 +1 @@\n+{}",
        "x".repeat(AUTO_READ_BYTES / PR_FILES_PER_PAGE)
    );
    state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, &big), 1)),
        None,
        || tickets.issue(),
    );
    let ticket = tickets.issue();
    assert_eq!(state.resume(ticket), Some(2));
    let landed = state.land(
        ticket,
        2,
        Ok(PrFilesPage::of(full_page(100, &big), 2)),
        None,
        || tickets.issue(),
    );
    assert!(
        matches!(landed, Landed::Next(_, 3)),
        "past the budget once asked: {landed:?}"
    );
}

#[test]
fn a_refresh_mid_paging_drops_the_older_page_and_a_failed_refresh_keeps_the_listing() {
    let (mut state, mut tickets, first) = reading();
    let Landed::Next(second, 2) = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n+x"), 1)),
        None,
        || tickets.issue(),
    ) else {
        panic!("next");
    };
    let again = tickets.issue();
    state.reread(again);
    assert_eq!(
        state.land(
            second,
            2,
            Ok(PrFilesPage::of(vec![edit("old")], 2)),
            None,
            || { tickets.issue() }
        ),
        Landed::Stale,
        "the earlier read's page does not join the new read"
    );
    state.land(again, 1, Err("HTTP 502".into()), None, || tickets.issue());
    let FilesView::Ready { files, more, .. } = files_view(Some(&state), None, unmarked) else {
        panic!("the earlier listing stays");
    };
    assert_eq!(files.len(), 100);
    assert_eq!(more, FilesMore::RefreshFailed("HTTP 502".into()));
    let retry = tickets.issue();
    assert_eq!(
        state.resume(retry),
        Some(1),
        "Try again reads the first page again"
    );
    assert!(
        state.listing.replacing(),
        "still in place of the earlier listing"
    );
}

#[test]
fn a_file_on_a_page_not_read_yet_leaves_no_other_file_shown() {
    let (mut state, mut tickets, first) = reading();
    let landed = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, "@@ -1 +1 @@\n+x"), 1)),
        Some("head"),
        || tickets.issue(),
    );
    let Landed::Next(second, 2) = landed else {
        panic!("a full page leads to the next: {landed:?}");
    };
    assert_eq!(state.shown_path(), Some("f0"));
    state.show_listed("later");
    assert_eq!(state.shown_path(), None, "\"f0\" does not stand in for it");
    assert_eq!(state.chosen.as_deref(), Some("later"));
    // Its page lands: it is shown.
    state.land(
        second,
        2,
        Ok(PrFilesPage::of(vec![edit("later")], 2)),
        Some("head"),
        || tickets.issue(),
    );
    assert_eq!(state.shown_path(), Some("later"));
    // With every page read, a path no page brings changes nothing.
    state.show_listed("nowhere");
    assert_eq!(state.shown_path(), Some("later"));
    assert_eq!(state.chosen.as_deref(), Some("later"));
}

#[test]
fn only_a_complete_listing_rules_out_a_missing_drafts_file() {
    let (mut state, mut tickets, first) = reading();
    let Landed::Next(second, _) = state.land(
        first,
        1,
        Ok(PrFilesPage::of(full_page(0, ""), 1)),
        Some("head"),
        || tickets.issue(),
    ) else {
        panic!("first page");
    };
    let missing = LineRange {
        path: "absent".into(),
        side: Side::New,
        start: 1,
        end: 1,
        revision: "head".into(),
    };
    assert_eq!(state.anchors(&missing), None);
    state.land(
        second,
        2,
        Ok(PrFilesPage::of(Vec::new(), 2)),
        Some("head"),
        || tickets.issue(),
    );
    assert_eq!(state.anchors(&missing), Some(false));
    state.listing.cap_for_test();
    assert_eq!(state.anchors(&missing), None);
}
