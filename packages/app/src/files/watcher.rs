//! File-system watcher for the left-dock Files view.
//!
//! Per-lane recursive `notify::RecommendedWatcher`. Raw events are debounced
//! on a dedicated thread (30 ms window) that blocks on `recv()`, so it parks
//! at zero CPU when idle. Bursts above `BULK_THRESHOLD` collapse to one `Bulk`
//! event. Paths inside `.git/` are filtered out: forwarding `.git/index`
//! stat-cache writes would let `refresh_git_status` retrigger itself in a
//! loop. Working-tree changes live outside `.git/`, so nothing user-visible
//! is missed.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use notify::{Event, EventKind};

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(30);
const BULK_THRESHOLD: usize = 100;

/// Debounced filesystem event delivered to `Workspace`.
#[derive(Debug, Clone)]
pub enum DebouncedEvent {
    /// Path set inside a single 30 ms window, excluding deletions.
    /// Caller reloads each parent directory.
    Changed { paths: Vec<PathBuf> },
    /// Paths that `notify` reported with `EventKind::Remove(_)`.
    /// Caller removes the corresponding subtree directly — avoids the
    /// NotFound race window where a follow-up parent reload would race
    /// the deletion.
    Removed { paths: Vec<PathBuf> },
    /// More than `BULK_THRESHOLD` paths reported in one window —
    /// caller should reload from the root + every currently-expanded
    /// directory.
    Bulk,
    /// Fatal watcher error (e.g. backing kernel queue lost). Surfaces
    /// in the status bar; manual refresh is the fallback.
    Error(String),
}

/// Owns the `notify::Watcher` plus the debounce thread. The watcher
/// stops when this struct is dropped.
pub struct FileTreeWatcher {
    /// `notify::Watcher`; stops the kernel-side watch on drop. Held
    /// in a field so it lives as long as `FileTreeWatcher`.
    _watcher: super::watch_backend::WatchBackend,
    /// Receiver of debounced events. The `Workspace` polling task
    /// drains this on each tick.
    pub events_rx: mpsc::Receiver<DebouncedEvent>,
}

impl FileTreeWatcher {
    pub fn new(root: PathBuf) -> Result<Self, notify::Error> {
        let (raw_tx, raw_rx) = mpsc::sync_channel::<Result<Event, String>>(256);
        let watcher = super::watch_backend::WatchBackend::new(root, raw_tx)?;

        let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
        std::thread::spawn(move || debounce_loop(raw_rx, out_tx));
        Ok(Self {
            _watcher: watcher,
            events_rx: out_rx,
        })
    }
}

fn debounce_loop(
    raw_rx: mpsc::Receiver<Result<Event, String>>,
    out_tx: mpsc::Sender<DebouncedEvent>,
) {
    super::debounce::debounce(
        raw_rx,
        DEBOUNCE_WINDOW,
        Batch::absorb,
        |batch| batch.flush(&out_tx),
        |msg| {
            let _ = out_tx.send(DebouncedEvent::Error(msg));
        },
    );
}

/// Paths gathered in one debounce window, or `bulk` once a rescan asked for
/// the whole tree.
#[derive(Default)]
struct Batch {
    bulk: bool,
    changed: Vec<PathBuf>,
    removed: Vec<PathBuf>,
}

impl Batch {
    /// Route `notify::EventKind::Remove(_)` to `removed`; everything else
    /// (Create / Modify / Access / Any / Other) to `changed`. Paths inside
    /// `.git/` are dropped here (see module docs).
    fn absorb(&mut self, ev: Event) {
        if ev.need_rescan() {
            self.bulk = true;
            return;
        }
        let remaining = BULK_THRESHOLD.saturating_sub(self.changed.len() + self.removed.len());
        let bucket = if matches!(ev.kind, EventKind::Remove(_)) {
            &mut self.removed
        } else {
            &mut self.changed
        };
        bucket.extend(
            ev.paths
                .into_iter()
                .filter(|p| !path_inside_git_dir(p))
                .take(remaining),
        );
    }

    fn flush(self, tx: &mpsc::Sender<DebouncedEvent>) {
        let total = self.changed.len() + self.removed.len();
        if self.bulk || total >= BULK_THRESHOLD {
            let _ = tx.send(DebouncedEvent::Bulk);
            return;
        }
        if !self.removed.is_empty() {
            let _ = tx.send(DebouncedEvent::Removed {
                paths: self.removed,
            });
        }
        if !self.changed.is_empty() {
            let _ = tx.send(DebouncedEvent::Changed {
                paths: self.changed,
            });
        }
    }
}

/// True when any component of `path` equals `.git` — matches `.git/`
/// at any depth. `.gitignore` and similar top-level dotfiles are
/// unaffected because they are not directories.
fn path_inside_git_dir(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str() == std::ffi::OsStr::new(".git"))
}

#[cfg(test)]
mod tests;
