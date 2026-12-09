//! Reattach native watchers after backend errors without blocking the UI thread.

use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

pub(super) struct WatchBackend {
    _stop: mpsc::Sender<()>,
}

fn attach(
    root: &Path,
    output: mpsc::SyncSender<Result<Event, String>>,
    failed: Arc<AtomicBool>,
    overflow: Arc<AtomicBool>,
) -> Result<RecommendedWatcher, notify::Error> {
    let reroot = Reroot::new(root);
    let watched_root = root.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |event: Result<Event, notify::Error>| {
        let event = event.map(|mut event| {
            reroot.apply(&mut event);
            event
        });
        if event.as_ref().is_err() || event.as_ref().is_ok_and(|e| moves_root(e, &watched_root)) {
            failed.store(true, Ordering::Release);
        }
        deliver(&output, event.map_err(|error| error.to_string()), &overflow);
    })?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok(watcher)
}

/// Rewrites event paths into the spelling the caller watched. FSEvents
/// reports resolved paths (`/private/var` for `/var`, a symlink's target),
/// so without this every consumer would have to resolve its root per event.
struct Reroot {
    resolved: PathBuf,
    given: PathBuf,
}

impl Reroot {
    fn new(given: &Path) -> Self {
        Self {
            resolved: daruda_core::path::canonicalize_or_self(given),
            given: given.to_path_buf(),
        }
    }

    fn apply(&self, event: &mut Event) {
        if self.resolved == self.given {
            return;
        }
        for path in &mut event.paths {
            // A root whose link points at its own ancestor already starts
            // with `resolved` in the given spelling.
            if path.starts_with(&self.given) {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(&self.resolved) {
                *path = self.given.join(rel);
            }
        }
    }
}

/// Whether `event` says the watched root itself was removed or renamed. The
/// identity poll misses a deleted root whose inode its successor reuses.
fn moves_root(event: &Event, root: &Path) -> bool {
    matches!(
        event.kind,
        EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_))
    ) && event.paths.iter().any(|path| path == root)
}

fn deliver(
    output: &mpsc::SyncSender<Result<Event, String>>,
    event: Result<Event, String>,
    overflow: &AtomicBool,
) -> bool {
    match output.try_send(event) {
        Ok(()) => true,
        Err(mpsc::TrySendError::Full(_)) => {
            overflow.store(true, Ordering::Release);
            true
        }
        Err(mpsc::TrySendError::Disconnected(_)) => false,
    }
}

fn rescan() -> Event {
    let mut event = Event::new(EventKind::Any);
    event.attrs.set_flag(notify::event::Flag::Rescan);
    event
}

impl WatchBackend {
    pub(super) fn new(
        root: PathBuf,
        output: mpsc::SyncSender<Result<Event, String>>,
    ) -> Result<Self, notify::Error> {
        let failed = Arc::new(AtomicBool::new(false));
        let overflow = Arc::new(AtomicBool::new(false));
        // Held only to keep the native watch alive until replaced or stopped.
        let mut _watcher = attach(&root, output.clone(), failed.clone(), overflow.clone())?;
        let mut root_id = daruda_core::path::file_id(&root).ok();
        let (stop, stopped) = mpsc::channel();
        std::thread::spawn(move || {
            let mut delay = Duration::from_secs(1);
            loop {
                match stopped.recv_timeout(delay) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    _ => return,
                }
                // Windows keeps watching a renamed root through its old handle
                // and reports no error; only the name's new identity shows it.
                let current = daruda_core::path::file_id(&root).ok();
                if current.is_none() || root_id != current {
                    failed.store(true, Ordering::Release);
                }
                if overflow.swap(false, Ordering::AcqRel)
                    && !deliver(&output, Ok(rescan()), &overflow)
                {
                    return;
                }
                if !failed.swap(false, Ordering::AcqRel) {
                    delay = Duration::from_secs(1);
                    continue;
                }
                match attach(&root, output.clone(), failed.clone(), overflow.clone()) {
                    Ok(replacement) => {
                        _watcher = replacement;
                        root_id = current;
                        if !deliver(&output, Ok(rescan()), &overflow) {
                            return;
                        }
                        delay = Duration::from_secs(1);
                    }
                    Err(error) => {
                        failed.store(true, Ordering::Release);
                        if !deliver(&output, Err(error.to_string()), &overflow) {
                            return;
                        }
                        delay = (delay * 2).min(Duration::from_secs(30));
                    }
                }
            }
        });
        Ok(Self { _stop: stop })
    }
}

#[cfg(test)]
mod tests;
