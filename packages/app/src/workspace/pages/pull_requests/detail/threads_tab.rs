//! The Threads tab's state: the unresolved threads as read, the head they
//! were read at, which are shown in full, and the work on each.

use std::collections::HashSet;

use daruda_github::{ReviewThread, ReviewThreads};

use super::thread_actions::{Settled, ThreadsWork};
use super::{Load, ReadSlot, ReadTicket};

#[derive(Debug, Default)]
pub(in crate::workspace) struct ThreadsTab {
    /// The unresolved threads, read when their tab is first shown.
    read: Option<ReadSlot<ReviewThreads>>,
    /// The detail head paired with the last successful thread read. As with
    /// the files listing, a concurrent detail read supplies it on landing.
    head: Option<String>,
    /// Review threads shown in full, by GitHub id.
    expanded: HashSet<String>,
    /// Replies being written and actions on threads; it keeps its own
    /// rules, so the tab only holds it.
    pub(super) work: ThreadsWork,
}

impl ThreadsTab {
    /// Read the threads afresh, showing nothing until `ticket` lands.
    pub(super) fn begin_read(&mut self, ticket: ReadTicket) {
        self.read = Some(ReadSlot::reading(ticket));
    }

    /// Read them again in place, if they are held; what is shown stays
    /// until the answer.
    pub(super) fn reread(&mut self, ticket: ReadTicket) -> bool {
        self.read.as_mut().map(|read| read.reread(ticket)).is_some()
    }

    /// Let go of what was read; shown again, it is read again.
    pub(super) fn dropped(&mut self) {
        self.read = None;
        self.head = None;
    }

    pub(super) fn slot(&self) -> Option<&ReadSlot<ReviewThreads>> {
        self.read.as_ref()
    }

    pub(super) fn slot_mut(&mut self) -> Option<&mut ReadSlot<ReviewThreads>> {
        self.read.as_mut()
    }

    pub(super) fn load(&self) -> Option<&Load<ReviewThreads>> {
        self.read.as_ref().map(ReadSlot::load)
    }

    /// The thread `thread` as last read, even while a refresh is out.
    pub(super) fn last_known(&self, thread: &str) -> Option<&ReviewThread> {
        self.read
            .as_ref()
            .and_then(ReadSlot::last_known)
            .and_then(|threads| threads.threads.iter().find(|item| item.id == thread))
    }

    /// The head commit the threads shown were read at, once known.
    pub(super) fn head(&self) -> Option<&str> {
        self.head.as_deref()
    }

    /// The detail read landed with `head`: threads read while it was out
    /// take it, as the files listing does.
    pub(super) fn detail_read(&mut self, head: Option<String>) {
        if self.head.is_none() && self.read.as_ref().and_then(ReadSlot::confirmed).is_some() {
            self.head = head;
        }
    }

    pub(super) fn is_expanded(&self, thread: &str) -> bool {
        self.expanded.contains(thread)
    }

    pub(super) fn toggle_expanded(&mut self, thread: &str) {
        if !self.expanded.remove(thread) {
            self.expanded.insert(thread.to_owned());
        }
    }

    pub(super) fn expand(&mut self, thread: String) {
        self.expanded.insert(thread);
    }

    /// The read under `ticket` answered; `head` is the detail's as read
    /// now. `None` when it is not the read waited on (or none is held).
    /// Otherwise threads resolved since are no longer expanded, and the
    /// work settles against what was read: the replies it settled, and how.
    pub(super) fn land(
        &mut self,
        ticket: ReadTicket,
        answer: Result<ReviewThreads, String>,
        head: Option<String>,
    ) -> Option<Vec<(String, Settled)>> {
        let slot = self.read.as_mut()?;
        let failed = answer.is_err();
        // A failed refresh leaves the threads shown up; a reply waiting on it
        // stays unconfirmed, not checked against the threads read before.
        if !slot.land_keeping_ready(ticket, answer) {
            return None;
        }
        let read = match slot.load() {
            Load::Ready(threads) if !failed => Some(threads),
            Load::Ready(_) | Load::Loading | Load::Failed(_) => None,
        };
        if let Some(threads) = read {
            self.head = head;
            let open: HashSet<&str> = threads
                .threads
                .iter()
                .map(|thread| thread.id.as_str())
                .collect();
            self.expanded
                .retain(|thread| open.contains(thread.as_str()));
        }
        Some(self.work.threads_read(ticket, read))
    }

    /// Hold `read` as the threads shown, for a test to start from.
    #[cfg(test)]
    pub(super) fn hold_for_test(&mut self, read: ReadSlot<ReviewThreads>) {
        self.read = Some(read);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn threads(ids: &[&str]) -> ReviewThreads {
        ReviewThreads {
            threads: ids
                .iter()
                .map(|id| ReviewThread {
                    id: (*id).into(),
                    ..ReviewThread::default()
                })
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn a_read_keeps_only_listed_threads_expanded_and_takes_its_head() {
        let mut tickets = super::super::read_slot::Tickets::default();
        let mut tab = ThreadsTab::default();
        let first = tickets.issue();
        tab.begin_read(first);
        tab.toggle_expanded("gone");
        tab.toggle_expanded("kept");
        let settled = tab.land(first, Ok(threads(&["kept"])), Some("h1".into()));
        assert_eq!(settled.map(|s| s.len()), Some(0));
        assert!(tab.is_expanded("kept"));
        assert!(!tab.is_expanded("gone"));
        assert_eq!(tab.head(), Some("h1"));
        // A stale answer lands nowhere.
        assert!(tab.land(first, Ok(threads(&[])), None).is_none());
        tab.dropped();
        assert_eq!(tab.head(), None);
        assert!(tab.load().is_none());
    }
}
