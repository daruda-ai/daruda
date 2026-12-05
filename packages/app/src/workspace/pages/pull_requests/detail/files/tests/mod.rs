use daruda_github::{FileChange, PR_FILES_PER_PAGE, PrFile, PrFilesPage};

use super::*;
use crate::workspace::pages::pull_requests::detail::progress::{PlaceFile, Viewed};
use crate::workspace::pages::pull_requests::detail::read_slot::Tickets;

mod paging;
mod revisions;
mod viewing;

pub(super) fn file(path: &str, change: FileChange, patch: Option<&str>) -> PrFile {
    PrFile {
        path: path.into(),
        change,
        additions: 2,
        deletions: 1,
        patch: patch.map(str::to_owned),
        blob: Some(format!("{path}@{}", patch.unwrap_or_default())),
    }
}

pub(super) fn edit(path: &str) -> PrFile {
    file(path, FileChange::Modified, Some("@@ -1 +1 @@\n-x\n+y"))
}

pub(super) fn full_page(from: usize, patch: &str) -> Vec<PrFile> {
    (from..from + PR_FILES_PER_PAGE)
        .map(|n| file(&format!("f{n}"), FileChange::Modified, Some(patch)))
        .collect()
}

/// No file marked viewed.
pub(super) fn unmarked(_: &PrFile) -> Viewed {
    Viewed::No
}

/// A state reading page 1, and the tickets it was issued from.
pub(super) fn reading() -> (FilesState, Tickets, ReadTicket) {
    let mut tickets = Tickets::default();
    let ticket = tickets.issue();
    (FilesState::reading(ticket), tickets, ticket)
}

pub(super) fn landed(paths: &[&str], patch: &str) -> (FilesState, Tickets) {
    let (mut state, mut tickets, first) = reading();
    let files = paths
        .iter()
        .map(|path| file(path, FileChange::Modified, Some(patch)))
        .collect();
    state.land(first, 1, Ok(PrFilesPage::of(files, 1)), None, || {
        tickets.issue()
    });
    (state, tickets)
}

pub(super) fn recovered() -> crate::workspace::pages::pull_requests::detail::recover::Recovered {
    crate::workspace::pages::pull_requests::detail::recover::Recovered {
        patch: "@@ -1 +1 @@\n-a\n+b".into(),
        merge_base: "base".into(),
    }
}
