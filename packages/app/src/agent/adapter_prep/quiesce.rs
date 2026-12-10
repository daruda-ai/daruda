//! Lets the quit hook end adapter preparations: a flag they poll as
//! cancellation, and a count the hook waits on.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

/// Which preparations are running, and whether they have been told to end.
pub(super) struct Quiesce {
    quitting: AtomicBool,
    running: Mutex<usize>,
    idle: Condvar,
}

impl Quiesce {
    pub(super) const fn new() -> Self {
        Self {
            quitting: AtomicBool::new(false),
            running: Mutex::new(0),
            idle: Condvar::new(),
        }
    }

    pub(super) fn enter(&self) -> Running<'_> {
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Running(self)
    }

    pub(super) fn begin_quit(&self) {
        self.quitting.store(true, Ordering::Release);
    }

    pub(super) fn quitting(&self) -> bool {
        self.quitting.load(Ordering::Acquire)
    }

    pub(super) fn wait_idle(&self, until: Instant) -> bool {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        while *running > 0 {
            let Some(left) = until
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())
            else {
                return false;
            };
            running = self
                .idle
                .wait_timeout(running, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

/// One running preparation; dropping it is what `wait_idle` waits for.
pub(super) struct Running<'a>(&'a Quiesce);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut running = self
            .0
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *running -= 1;
        if *running == 0 {
            self.0.idle.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn quit_waits_for_running_preparations_until_the_deadline() {
        let quiesce = Quiesce::new();
        assert!(quiesce.wait_idle(Instant::now()), "nothing is running");
        assert!(!quiesce.quitting());

        let running = quiesce.enter();
        quiesce.begin_quit();
        assert!(quiesce.quitting());
        assert!(
            !quiesce.wait_idle(Instant::now() + Duration::from_millis(20)),
            "a preparation that never ends is given up on at the deadline"
        );

        std::thread::scope(|scope| {
            // Ends once it sees the quit, as a preparation's poll does.
            scope.spawn(|| {
                while !quiesce.quitting() {
                    std::thread::yield_now();
                }
                drop(running);
            });
            assert!(quiesce.wait_idle(Instant::now() + Duration::from_secs(30)));
        });
    }

    #[test]
    fn quit_waits_for_every_running_preparation() {
        let quiesce = Quiesce::new();
        let first = quiesce.enter();
        let second = quiesce.enter();
        drop(first);
        assert!(!quiesce.wait_idle(Instant::now() + Duration::from_millis(20)));
        drop(second);
        assert!(quiesce.wait_idle(Instant::now()));
    }
}
