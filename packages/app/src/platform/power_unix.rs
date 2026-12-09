//! macOS and Linux hold sleep inhibition through a helper child process.
//!
//! The child is tied to daruda's lifetime, so a crash never leaves the
//! machine inhibited: `caffeinate -w` watches our pid, and Linux's `cat`
//! reads EOF once the stdin pipe this lease holds closes.

use super::{PowerError, SleepLease};
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// Which helper builds the inhibition, chosen once from the build target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SleepOs {
    MacOs,
    Linux,
}

impl SleepOs {
    fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

const CAFFEINATE: &str = "/usr/bin/caffeinate";
const SYSTEMD_INHIBIT: &str = "systemd-inhibit";
/// Shown only by `systemd-inhibit --list`, beside other inhibitors' English
/// reasons, so it stays an untranslated diagnostic like a log line.
const LINUX_INHIBIT_WHY: &str = "Agent work in progress";
/// A helper that exits sooner than this after starting was refused (no
/// logind, polkit); one that ran longer simply ended and is started again.
const EARLY_EXIT: Duration = Duration::from_secs(5);

/// Program and arguments that inhibit system sleep for `pid`'s lifetime.
pub(super) fn sleep_command(os: SleepOs, pid: u32) -> (&'static str, Vec<String>) {
    match os {
        // -i: idle sleep, -s: system sleep on AC, -w: exit with `pid`.
        SleepOs::MacOs => (
            CAFFEINATE,
            ["-i", "-s", "-w"]
                .into_iter()
                .map(str::to_owned)
                .chain([pid.to_string()])
                .collect(),
        ),
        SleepOs::Linux => (
            SYSTEMD_INHIBIT,
            vec![
                "--what=sleep".to_owned(),
                "--who=daruda".to_owned(),
                format!("--why={LINUX_INHIBIT_WHY}"),
                "--mode=block".to_owned(),
                "cat".to_owned(),
            ],
        ),
    }
}

/// Holds inhibition for as long as its child runs.
pub(super) struct ChildLease {
    program: &'static str,
    args: Vec<String>,
    /// The running helper and when it started.
    child: Option<(Child, Instant)>,
    /// How the last child ended right after starting, until the next hold
    /// reports it.
    exited: Option<ExitStatus>,
    early_exit: Duration,
}

impl ChildLease {
    pub(super) fn for_this_os() -> Self {
        let (program, args) = sleep_command(SleepOs::current(), std::process::id());
        Self::new(program, args)
    }

    fn new(program: &'static str, args: Vec<String>) -> Self {
        Self {
            program,
            args,
            child: None,
            exited: None,
            early_exit: EARLY_EXIT,
        }
    }

    fn spawn(&self) -> Result<Child, PowerError> {
        // stdin stays piped for the child's lifetime: closing it is the
        // Linux helper's release signal and harmless to `caffeinate`.
        daruda_core::process::command(self.program)
            .args(&self.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(PowerError::Spawn)
    }

    fn release(&mut self) -> Result<(), PowerError> {
        self.exited = None;
        let Some((mut child, _)) = self.child.take() else {
            return Ok(());
        };
        drop(child.stdin.take());
        child.kill().map_err(PowerError::Os)?;
        // A killed child is reaped at once, so this blocks the GUI thread
        // only for the kernel's exit bookkeeping.
        child.wait().map(|_| ()).map_err(PowerError::Os)
    }
}

impl SleepLease for ChildLease {
    fn set_active(&mut self, active: bool) -> Result<(), PowerError> {
        if !active {
            return self.release();
        }
        if self.is_held() {
            return Ok(());
        }
        // A helper that quit on its own (no logind, a polkit refusal) would
        // quit again at once; report it so the caller pauses before retrying.
        if let Some(status) = self.exited.take() {
            return Err(PowerError::Exited(status));
        }
        self.child = Some((self.spawn()?, Instant::now()));
        Ok(())
    }

    fn is_held(&mut self) -> bool {
        let Some((child, started)) = self.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                if started.elapsed() < self.early_exit {
                    self.exited = Some(status);
                }
                self.child = None;
                false
            }
            // An unanswerable status keeps the child: respawning beside a
            // live one would stack inhibitors.
            Ok(None) | Err(_) => true,
        }
    }
}

impl Drop for ChildLease {
    fn drop(&mut self) {
        if let Err(error) = self.release() {
            crate::platform::report_error(
                "desktop.power.lease",
                "Sleep inhibitor release failed",
                &error,
            );
        }
    }
}

#[cfg(test)]
// Loaded through `#[path]`, so the child file needs its path spelled out.
#[path = "power_unix/tests.rs"]
mod tests;
