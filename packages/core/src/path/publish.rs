//! Publishing a fully written temporary file over its destination.

use std::io;
use std::path::Path;
use std::time::Duration;

use super::io_error::{FileAccessFailure, classify};

const ATTEMPTS: u32 = 4;

/// Rename `staged` over `target`, replacing it atomically.
///
/// On Windows a reader or scanner that opened `target` without delete
/// sharing makes the rename fail with a sharing or lock violation that
/// clears within milliseconds, so those failures are retried briefly.
///
/// The retries sleep the calling thread for at most 150 ms in total
/// (25 + 50 + 75 ms across `ATTEMPTS`); callers that persist from the UI
/// thread accept that bound as a stall on a contended Windows destination.
pub fn persist(staged: tempfile::NamedTempFile, target: &Path) -> io::Result<()> {
    persist_retrying(staged, target, is_transient, std::thread::sleep)
}

fn is_transient(error: &io::Error) -> bool {
    matches!(
        classify(error),
        FileAccessFailure::SharingViolation | FileAccessFailure::LockViolation
    )
}

fn persist_retrying(
    mut staged: tempfile::NamedTempFile,
    target: &Path,
    transient: impl Fn(&io::Error) -> bool,
    sleep: impl Fn(Duration),
) -> io::Result<()> {
    let mut attempt = 1;
    loop {
        #[allow(clippy::disallowed_methods)] // The one sanctioned publish site.
        match staged.persist(target) {
            Ok(_) => return Ok(()),
            Err(error) if attempt < ATTEMPTS && transient(&error.error) => {
                staged = error.file;
                sleep(Duration::from_millis(25 * u64::from(attempt)));
                attempt += 1;
            }
            Err(error) => return Err(error.error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::Write as _;

    #[test]
    fn publishes_the_staged_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.txt");
        std::fs::write(&target, "old").unwrap();
        let mut staged = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        staged.write_all(b"new").unwrap();
        persist(staged, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
    }

    /// A directory target makes every rename fail, standing in for a
    /// destination another process holds.
    #[test]
    fn retries_only_transient_failures_and_gives_up_after_the_bound() {
        for (transient, expected_attempts) in [(true, ATTEMPTS), (false, 1)] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("busy");
            std::fs::create_dir(&target).unwrap();
            std::fs::write(target.join("keep"), "x").unwrap();
            let staged = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            let attempts = Cell::new(0);
            let result = persist_retrying(
                staged,
                &target,
                |_| {
                    attempts.set(attempts.get() + 1);
                    transient
                },
                |_| {},
            );
            assert!(result.is_err(), "transient={transient}");
            // The classifier is not consulted on the final attempt.
            let consulted = if transient { expected_attempts - 1 } else { 1 };
            assert_eq!(attempts.get(), consulted, "transient={transient}");
        }
    }
}
