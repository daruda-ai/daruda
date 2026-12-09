//! A run's stop switch, and the waits that watch it.

use std::time::Duration;

/// The cancel token carries no waker, so watching it means polling. Short
/// against anything a node does, and an idle timer costs nothing.
const CANCEL_POLL: Duration = Duration::from_millis(20);

/// What a run's stop reports. There is no cancel variant on
/// [`NodeFailure`](super::NodeFailure) and there should not be: the scheduler
/// discards this outcome the moment it sees the token set, so this text only
/// ever reaches a runner test.
pub(crate) const CANCELED: &str = "the run was canceled";

/// Both runners race a wait against work. This crate is GPUI-free, so there
/// is no `BackgroundExecutor` to time on.
pub(crate) async fn sleep(duration: Duration) {
    // ALLOW: no BackgroundExecutor exists here, and the durations are
    // resolved config the suite sets.
    #[allow(clippy::disallowed_methods)]
    smol::Timer::after(duration).await;
}

/// Resolves once the run's stop switch is set.
pub(crate) async fn canceled(cancel: &CancelToken) {
    while !cancel.is_canceled() {
        sleep(CANCEL_POLL).await;
    }
}

/// A run's stop switch. Cloneable and cheap so the host can hold one half
/// while the run holds the other; the engine spawns nothing, so this is
/// the whole of what the engine offers for stopping a run.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(std::sync::Arc<std::sync::atomic::AtomicU8>);

/// Why a run was told to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopKind {
    /// A person's Stop or the overage switch: the run ends `Canceled`.
    Stop,
    /// The app is quitting. Its processes end, and nothing about an ending
    /// is recorded, so the run reads as crashed and resumes like one.
    ShutDown,
}

const RUNNING: u8 = 0;
const STOPPED: u8 = 1;
const SHUT_DOWN: u8 = 2;

impl CancelToken {
    /// A stop. One that lands after a shutdown leaves it a shutdown: the
    /// app is going either way, and the run should stay resumable.
    pub fn cancel(&self) {
        // SILENT-OK: a token already stopped or shut down stays as it is.
        let _ = self.0.compare_exchange(
            RUNNING,
            STOPPED,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        );
    }

    /// The app is quitting; it outranks a stop that has not ended the run.
    pub fn shut_down(&self) {
        self.0.store(SHUT_DOWN, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn is_canceled(&self) -> bool {
        self.kind().is_some()
    }

    pub fn kind(&self) -> Option<StopKind> {
        match self.0.load(std::sync::atomic::Ordering::SeqCst) {
            RUNNING => None,
            SHUT_DOWN => Some(StopKind::ShutDown),
            _ => Some(StopKind::Stop),
        }
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        self.kind() == Some(StopKind::ShutDown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shutdown_outranks_a_stop_whichever_lands_first() {
        for (label, shut_down_first) in
            [("stop then shutdown", false), ("shutdown then stop", true)]
        {
            let token = CancelToken::default();
            assert_eq!(token.kind(), None, "{label}: a fresh token is running");
            if shut_down_first {
                token.shut_down();
                token.cancel();
            } else {
                token.cancel();
                assert_eq!(token.kind(), Some(StopKind::Stop), "{label}");
                token.shut_down();
            }
            assert_eq!(token.kind(), Some(StopKind::ShutDown), "{label}");
            assert!(token.is_canceled(), "{label}");
            assert!(token.is_shutting_down(), "{label}");
        }
    }

    /// The host holds one clone and the run the other; both see one switch.
    #[test]
    fn clones_share_the_switch() {
        let host = CancelToken::default();
        let run = host.clone();
        host.cancel();
        assert_eq!(run.kind(), Some(StopKind::Stop));
        assert!(!run.is_shutting_down());
    }

    #[test]
    fn canceled_resolves_once_the_switch_is_set() {
        let token = CancelToken::default();
        token.cancel();
        smol::block_on(canceled(&token));
    }
}
