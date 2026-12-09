//! Process-wide re-entrancy guard for the project-opening flows.

use std::sync::atomic::{AtomicBool, Ordering};

/// Set while an Open… / Open Recent flow runs, from its trigger until the
/// window it opens is installed. The folder picker is async, so without it a
/// rapid second trigger could overlap the first, and a `ReplaceCurrent` open
/// (which closes the active workspace window) could sweep the window the
/// first one just spawned.
static OPEN_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Ownership of the open-in-progress flag; dropping it ends the open flow.
///
/// A flow moves the guard into each continuation (the picker's async task,
/// its main-thread update), so cancellation, an early return, a dropped task,
/// or unwinding releases the flag without a matching manual call.
#[must_use = "dropping the guard immediately ends the open flow"]
pub(super) struct OpenGuard {
    flag: &'static AtomicBool,
}

impl OpenGuard {
    /// Claim the process-wide open flow; `None` while another one runs.
    pub(super) fn try_enter() -> Option<Self> {
        Self::try_enter_on(&OPEN_IN_PROGRESS)
    }

    /// The claim itself, over any flag, so tests use a flag of their own
    /// instead of contending for the process-wide one.
    fn try_enter_on(flag: &'static AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self { flag })
    }
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_enter_fails_until_the_first_guard_drops() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        let first = OpenGuard::try_enter_on(&FLAG).expect("the flag starts free");
        assert!(
            OpenGuard::try_enter_on(&FLAG).is_none(),
            "a held guard must refuse a second open"
        );
        drop(first);
        let again = OpenGuard::try_enter_on(&FLAG);
        assert!(again.is_some(), "dropping the guard must release the flag");
    }

    #[test]
    fn unwinding_past_the_guard_releases_it() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        let guard = OpenGuard::try_enter_on(&FLAG).expect("the flag starts free");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _held = guard;
            panic!("open flow failed mid-way");
        }));
        assert!(unwound.is_err());
        assert!(
            OpenGuard::try_enter_on(&FLAG).is_some(),
            "a panicking open flow must not leave the flag set"
        );
    }
}
