//! Which writer a connection's workers last opened, so taking its bot back
//! waits out that writer's lease instead of reporting it as another daruda's.
//!
//! The record is shared by a worker and every worker that replaces it for
//! the same connection: a replaced worker keeps its lease until its blocking
//! transport call returns, and its successor would otherwise read that lease
//! as foreign and idle a whole retry delay.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use daruda_store::inbox::InboxReleased;

use super::super::lock;

/// How long a replacement waits out its predecessor's writer before asking
/// again later. A writer normally drains within a command; one that does
/// not must not leave the connection connecting with no session behind it.
const RELEASE_PATIENCE: Duration = Duration::from_secs(30);

/// The writer a connection's workers last opened, and the bot it served.
struct Opened {
    bot: String,
    released: InboxReleased,
}

/// One connection's claims, passed from each worker to its replacement.
#[derive(Clone, Default)]
pub(crate) struct Handoff(Arc<Mutex<Option<Opened>>>);

impl Handoff {
    /// Take the connection's turn to claim and open a writer. Held from the
    /// claim until the writer is recorded, so a replacement asks only once
    /// its predecessor's writer is either known or never opened.
    ///
    /// A worker asks only after letting go of its own writer, and a writer's
    /// release never waits on this turn, so the wait inside cannot deadlock.
    pub(super) fn turn(&self) -> Turn<'_> {
        Turn(self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    #[cfg(test)]
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub(super) struct Turn<'a>(MutexGuard<'a, Option<Opened>>);

impl Turn<'_> {
    /// Claim `bot`, first waiting out the connection's own last writer on it.
    /// `None` when `stop` was raised during the wait, or the writer outlasted
    /// [`RELEASE_PATIENCE`]; the writer is then still owed to whoever asks
    /// next.
    pub(super) fn claim(
        &mut self,
        lock_root: &std::path::Path,
        bot: &str,
        stop: &AtomicBool,
    ) -> Option<lock::Claim> {
        self.claim_within(lock_root, bot, stop, RELEASE_PATIENCE)
    }

    fn claim_within(
        &mut self,
        lock_root: &std::path::Path,
        bot: &str,
        stop: &AtomicBool,
        patience: Duration,
    ) -> Option<lock::Claim> {
        let Some(own) = self.0.take_if(|opened| opened.bot == bot) else {
            return Some(lock::claim(lock_root, bot));
        };
        let deadline = Instant::now() + patience;
        let claim = lock::reclaim(lock_root, bot, &own.released, || {
            !stop.load(Ordering::Relaxed) && Instant::now() < deadline
        });
        if claim.is_none() {
            *self.0 = Some(own);
        }
        claim
    }

    /// Record the writer just opened for `bot` as the one to wait out next.
    pub(super) fn opened(&mut self, bot: &str, released: InboxReleased) {
        *self.0 = Some(Opened {
            bot: bot.to_owned(),
            released,
        });
    }
}

#[cfg(test)]
mod tests;
