//! What the Files tab lists: the files read page by page, how reading
//! stands, and the commit the listing was read at.

use std::cell::OnceCell;
use std::collections::HashMap;

use daruda_github::{PrFile, PrFilesPage};

use super::super::read_slot::ReadTicket;
use super::Landed;

/// Patch text read before pages stop being read on their own: a pull
/// request this large is read further only when asked.
pub(super) const AUTO_READ_BYTES: usize = 4 * 1024 * 1024;

/// Where reading the pages stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Paging {
    /// Page `page` is being read under `ticket`.
    Reading { ticket: ReadTicket, page: u32 },
    /// Stopped at the transfer budget; page `next` is read on request.
    Paused { next: u32 },
    /// Page `page` failed; what came before stays listed.
    Failed { page: u32, reason: String },
    /// Every page GitHub lists is read.
    Done,
}

/// A page that landed, before what follows it is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PageTaken {
    /// Not the read waited on.
    Stale,
    /// It failed; what came before stays listed.
    Failed,
    /// Its files are listed from index `first` on; `last` when no page
    /// follows on its own, and `next` the page GitHub lists after it.
    Took {
        first: usize,
        last: bool,
        next: Option<u32>,
    },
}

#[derive(Debug)]
pub(super) struct Listing {
    files: Vec<PrFile>,
    /// Duplicate basenames can acquire a new sibling when another page lands.
    parents: OnceCell<HashMap<String, String>>,
    /// The files listed are an earlier read's, until this read's first page
    /// lands: a refresh keeps them up meanwhile.
    replacing: bool,
    paging: Paging,
    /// GitHub's cap stopped the listing.
    capped: bool,
    patch_bytes: usize,
    /// Patch text after which pages stop being read on their own; lifted
    /// when the person asks for the rest.
    budget: usize,
    /// The head commit the listing was read at, once known. GitHub's file
    /// listing names no commit, so it is the pull request's head as last
    /// read, taken when the first page lands or when that read lands later.
    revision: Option<String>,
}

impl Listing {
    pub(super) fn reading(ticket: ReadTicket) -> Self {
        Self {
            files: Vec::new(),
            parents: OnceCell::new(),
            replacing: false,
            paging: Paging::Reading { ticket, page: 1 },
            capped: false,
            patch_bytes: 0,
            budget: AUTO_READ_BYTES,
            revision: None,
        }
    }

    /// Read again from the first page; what is listed stays up until it
    /// lands.
    pub(super) fn reread(&mut self, ticket: ReadTicket) {
        self.replacing = !self.files.is_empty();
        self.paging = Paging::Reading { ticket, page: 1 };
        self.budget = AUTO_READ_BYTES;
    }

    pub(super) fn files(&self) -> &[PrFile] {
        &self.files
    }

    pub(super) fn find(&self, path: &str) -> Option<&PrFile> {
        self.files.iter().find(|file| file.path == path)
    }

    pub(super) fn find_mut(&mut self, path: &str) -> Option<&mut PrFile> {
        self.files.iter_mut().find(|file| file.path == path)
    }

    pub(super) fn position(&self, path: &str) -> Option<usize> {
        self.files.iter().position(|file| file.path == path)
    }

    /// Each listed file's parent directory, where basenames repeat.
    pub(super) fn parents(
        &self,
        of: impl FnOnce(&[PrFile]) -> HashMap<String, String>,
    ) -> &HashMap<String, String> {
        self.parents.get_or_init(|| of(&self.files))
    }

    pub(super) fn paging(&self) -> &Paging {
        &self.paging
    }

    /// Whether a page is being read.
    pub(super) fn reading_a_page(&self) -> bool {
        matches!(self.paging, Paging::Reading { .. })
    }

    /// Whether the first page of a read is out.
    pub(super) fn reading_first_page(&self) -> bool {
        matches!(self.paging, Paging::Reading { page: 1, .. })
    }

    pub(super) fn replacing(&self) -> bool {
        self.replacing
    }

    pub(super) fn capped(&self) -> bool {
        self.capped
    }

    /// Whether every page GitHub lists is in, as far as it lists them.
    pub(super) fn complete(&self) -> bool {
        self.paging == Paging::Done && !self.replacing
    }

    pub(super) fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }

    pub(super) fn set_revision(&mut self, head: Option<&str>) {
        self.revision = head.map(str::to_owned);
    }

    /// The page being read, for a test to answer it late.
    #[cfg(test)]
    pub(super) fn waiting(&self) -> Option<(ReadTicket, u32)> {
        match self.paging {
            Paging::Reading { ticket, page } => Some((ticket, page)),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn cap_for_test(&mut self) {
        self.capped = true;
    }

    /// Take page `page` if it is the one waited on. Reading stays marked
    /// as on that page until [`Self::send_after`].
    pub(super) fn take(
        &mut self,
        ticket: ReadTicket,
        page: u32,
        answer: Result<PrFilesPage, String>,
    ) -> PageTaken {
        if self.paging != (Paging::Reading { ticket, page }) {
            return PageTaken::Stale;
        }
        let read = match answer {
            Ok(read) => read,
            Err(reason) => {
                self.paging = Paging::Failed { page, reason };
                return PageTaken::Failed;
            }
        };
        if self.replacing {
            self.files.clear();
            self.patch_bytes = 0;
            self.replacing = false;
        }
        self.patch_bytes += read
            .files
            .iter()
            .filter_map(|file| file.patch.as_ref())
            .map(String::len)
            .sum::<usize>();
        let first = self.files.len();
        self.files.extend(read.files);
        self.parents.take();
        self.capped = read.capped;
        PageTaken::Took {
            first,
            last: read.next.is_none() || self.over_budget(),
            next: read.next,
        }
    }

    fn over_budget(&self) -> bool {
        self.patch_bytes >= self.budget
    }

    /// After a page was taken: read `next` under a ticket from `issue`
    /// while the budget allows, else stop there or at the end.
    pub(super) fn send_after(
        &mut self,
        next: Option<u32>,
        issue: impl FnOnce() -> ReadTicket,
    ) -> Landed {
        match next {
            Some(page) if !self.over_budget() => {
                let ticket = issue();
                self.paging = Paging::Reading { ticket, page };
                Landed::Next(ticket, page)
            }
            Some(page) => {
                self.paging = Paging::Paused { next: page };
                Landed::Settled
            }
            None => {
                self.paging = Paging::Done;
                Landed::Settled
            }
        }
    }

    /// Read on from where reading stopped or failed. `None` when it did not.
    pub(super) fn resume(&mut self, ticket: ReadTicket) -> Option<u32> {
        let page = match self.paging {
            // Asked for the rest: read it all, past the budget.
            Paging::Paused { next } => {
                self.budget = usize::MAX;
                next
            }
            Paging::Failed { page, .. } => page,
            Paging::Reading { .. } | Paging::Done => return None,
        };
        self.paging = Paging::Reading { ticket, page };
        Some(page)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::read_slot::Tickets;
    use super::super::tests::edit;
    use super::*;

    fn page(paths: &[&str], next: Option<u32>) -> PrFilesPage {
        PrFilesPage {
            files: paths.iter().map(|path| edit(path)).collect(),
            next,
            capped: false,
        }
    }

    #[test]
    fn reading_stays_on_the_taken_page_until_what_follows_is_sent() {
        let mut tickets = Tickets::default();
        let first = tickets.issue();
        let mut listing = Listing::reading(first);
        let taken = listing.take(first, 1, Ok(page(&["a"], Some(2))));
        assert_eq!(
            taken,
            PageTaken::Took {
                first: 0,
                last: false,
                next: Some(2)
            }
        );
        assert!(listing.reading_first_page(), "still on page 1");
        let Landed::Next(second, 2) = listing.send_after(Some(2), || tickets.issue()) else {
            panic!("page 2 is read next");
        };
        assert_eq!(
            listing.take(first, 1, Ok(page(&[], None))),
            PageTaken::Stale
        );
        listing.take(second, 2, Ok(page(&["b"], None)));
        assert_eq!(
            listing.send_after(None, || tickets.issue()),
            Landed::Settled
        );
        assert!(listing.complete());
        assert_eq!(listing.position("b"), Some(1));
    }
}
