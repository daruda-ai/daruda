//! Runtime project ids: minted monotonically, never reused within a window.

use daruda_store::project::ProjectId;

/// The next runtime `ProjectId` this window hands out. Ids `0..n` are taken
/// by the projects the window started with; every later id comes from
/// [`Self::mint`], so a closed project's id is never handed out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::workspace) struct ProjectIds {
    next: ProjectId,
}

impl ProjectIds {
    /// Ids for a window whose first `taken` projects hold the dense ids
    /// `0..taken`.
    pub(in crate::workspace) fn after(taken: usize) -> Self {
        Self {
            next: taken as ProjectId,
        }
    }

    /// A fresh id, or `None` once the id space is exhausted.
    pub(in crate::workspace) fn mint(&mut self) -> Option<ProjectId> {
        let id = self.next;
        self.next = self.next.checked_add(1)?;
        Some(id)
    }

    /// The id the next [`Self::mint`] returns.
    #[cfg(test)]
    pub(in crate::workspace) fn peek(&self) -> ProjectId {
        self.next
    }
}

#[cfg(test)]
mod tests {
    use super::ProjectIds;

    #[test]
    fn ids_continue_after_the_taken_ones_and_stop_at_the_end() {
        let mut ids = ProjectIds::after(2);
        assert_eq!(ids.mint(), Some(2));
        assert_eq!(ids.mint(), Some(3));
        assert_eq!(ids.peek(), 4);

        let mut last = ProjectIds {
            next: daruda_store::project::ProjectId::MAX,
        };
        assert_eq!(last.mint(), None, "the last id is never handed out");
        assert_eq!(last.mint(), None, "an exhausted counter stays exhausted");
    }
}
