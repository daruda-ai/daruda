//! Reading whole a file whose patch GitHub did not send.

use super::*;

/// Reading one file's diff whole, at one listing's commit.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Recovering {
    path: String,
    revision: String,
    ticket: ReadTicket,
}

/// Files read whole: the one being read, why others could not be, and
/// what they were diffed against.
#[derive(Debug, Default)]
pub(super) struct Recovery {
    /// A file GitHub sent no patch for, being read whole or failed to.
    recovering: Option<Recovering>,
    /// Failures are pinned to content's revision and survive visits to other files.
    failures: HashMap<String, (String, RecoverFailure)>,
    /// The merge base a file read whole was diffed from, with the head it
    /// was found for: the same for every file of one listing.
    merge_base: Option<(String, String)>,
    /// The branch the pull request merged into when last read. Files read
    /// whole, and why they could not be, are against it.
    base: Option<String>,
}

/// A whole-file read that landed.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RecoveryLanded {
    /// Not the read waited on, or the listing moved off its commit.
    Stale,
    /// It failed; the failure is kept for the file.
    Failed,
    /// The file at `path` has `patch` now.
    Read { path: String, patch: String },
}

impl Recovery {
    /// A refreshed listing can reflect a repaired login or gh installation:
    /// only failures the file itself causes are kept.
    pub(super) fn reread(&mut self) {
        self.failures.retain(|_, (_, failure)| {
            matches!(failure, RecoverFailure::Binary | RecoverFailure::TooLarge)
        });
    }

    /// The listing was replaced: what was being read belonged to the old one.
    pub(super) fn listing_replaced(&mut self) {
        self.recovering = None;
    }

    /// The listing is at `head`: failures at other commits no longer hold.
    pub(super) fn keep_failures_at(&mut self, head: &str) {
        self.failures.retain(|_, (revision, _)| revision == head);
    }

    /// The pull request's base branch was read as `base`. `true` when it
    /// moved, letting go of what was read whole against the old one.
    pub(super) fn base_read(&mut self, base: &str) -> bool {
        match self.base.replace(base.to_owned()) {
            Some(old) if old != base => {
                self.failures.clear();
                self.merge_base = None;
                self.recovering = None;
                true
            }
            _ => false,
        }
    }

    fn failure(&self, shown: &Shown) -> Option<&RecoverFailure> {
        let (revision, failure) = self.failures.get(&shown.path)?;
        (shown.revision.as_ref() == Some(revision)).then_some(failure)
    }

    /// Start reading `file` whole at `revision`, shown as `shown`. `None`
    /// while another is read, or when its last failure cannot be retried.
    fn begin(
        &mut self,
        file: &PrFile,
        shown: &Shown,
        revision: String,
        ticket: ReadTicket,
    ) -> Option<RecoverStart> {
        if self.recovering.is_some()
            || self
                .failure(shown)
                .is_some_and(|failure| !failure.can_retry())
        {
            return None;
        }
        self.failures.remove(&file.path);
        self.recovering = Some(Recovering {
            path: file.path.clone(),
            revision: revision.clone(),
            ticket,
        });
        Some(RecoverStart {
            path: file.path.clone(),
            change: file.change.clone(),
            lines: file.additions + file.deletions,
            merge_base: self
                .merge_base
                .as_ref()
                .filter(|(head, _)| *head == revision)
                .map(|(_, base)| base.clone()),
            head: revision,
        })
    }

    /// Take the whole file's diff if it is the read waited on and the
    /// listing is still at its commit, `revision`.
    fn land(
        &mut self,
        ticket: ReadTicket,
        revision: Option<&str>,
        answer: Result<Recovered, RecoverFailure>,
    ) -> RecoveryLanded {
        let Some(recovering) = self
            .recovering
            .take_if(|held| held.ticket == ticket && revision == Some(held.revision.as_str()))
        else {
            return RecoveryLanded::Stale;
        };
        match answer {
            Ok(read) => {
                self.merge_base = Some((recovering.revision, read.merge_base));
                RecoveryLanded::Read {
                    path: recovering.path,
                    patch: read.patch,
                }
            }
            Err(failure) => {
                self.failures
                    .insert(recovering.path, (recovering.revision, failure));
                RecoveryLanded::Failed
            }
        }
    }

    fn view(&self, shown: &Shown) -> RecoveryView {
        let failure = self.failure(shown);
        match (&self.recovering, failure) {
            (Some(held), _) if held.path == shown.path => RecoveryView::Reading,
            (Some(_), failure) if failure.is_none_or(RecoverFailure::can_retry) => {
                RecoveryView::Busy
            }
            (_, Some(failure)) => RecoveryView::Failed(failure.clone()),
            _ => RecoveryView::Offered,
        }
    }

    #[cfg(test)]
    pub(super) fn merge_base(&self) -> Option<&(String, String)> {
        self.merge_base.as_ref()
    }

    #[cfg(test)]
    pub(super) fn hold_for_test(&mut self, merge_base: (String, String), failed: &str) {
        self.merge_base = Some(merge_base.clone());
        self.failures
            .insert(failed.to_owned(), (merge_base.0, RecoverFailure::Binary));
    }

    #[cfg(test)]
    pub(super) fn has_failures(&self) -> bool {
        !self.failures.is_empty()
    }
}

impl FilesState {
    /// Start reading the shown file whole: what to read, at the listing's
    /// commit. `None` unless GitHub sent no patch for it and the commit is
    /// known.
    pub(super) fn begin_recover(&mut self, ticket: ReadTicket) -> Option<RecoverStart> {
        let shown = self
            .shown
            .as_ref()
            .filter(|shown| shown.diff == FileDiff::TooLarge)?;
        let revision = self.listing.revision()?.to_owned();
        if shown.revision.as_ref() != Some(&revision) {
            return None;
        }
        let file = self.listing.find(&shown.path)?;
        self.recovery.begin(file, shown, revision, ticket)
    }

    /// Take the whole file's diff if it is the read waited on and the
    /// listing is still at its commit: it becomes the file's patch, as if
    /// GitHub had sent it.
    pub(super) fn land_recovered(
        &mut self,
        ticket: ReadTicket,
        answer: Result<Recovered, RecoverFailure>,
    ) -> bool {
        let (path, patch) = match self.recovery.land(ticket, self.listing.revision(), answer) {
            RecoveryLanded::Stale => return false,
            RecoveryLanded::Failed => return true,
            RecoveryLanded::Read { path, patch } => (path, patch),
        };
        if let Some(file) = self.listing.find_mut(&path) {
            file.patch = Some(patch);
        }
        if self.shown.as_ref().is_some_and(|shown| shown.path == path) {
            let drawn = self.drawn();
            self.build_shown(&path, drawn);
        }
        true
    }

    pub(super) fn recovery_view(&self, shown: &Shown) -> Option<RecoveryView> {
        let revision = self.listing.revision()?;
        if shown.diff != FileDiff::TooLarge || shown.revision.as_deref() != Some(revision) {
            return None;
        }
        Some(self.recovery.view(shown))
    }
}
