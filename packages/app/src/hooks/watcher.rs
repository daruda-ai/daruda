//! Filesystem watcher for `~/.daruda/status/`.
//!
//! Mirrors the [`super::handler`]'s atomic writes back into the
//! GPUI process: every status-file create / modify / remove translates
//! to a [`StatusEvent`] on a `mpsc::Receiver`, which the main loop
//! pumps into each open Workspace's `ClaudeStatusStore`.
//!
//! Same shape as `crate::watchers::config` — non-recursive watch on the
//! parent directory, with rename-via-tempfile handled by listening to
//! both Create and Modify event kinds.
//!
//! FSEvents rescan/drop recovery (sleep/wake) is handled by
//! [`crate::watchers::dir::spawn_dir_watcher`] via [`enumerate_status_dir`].

use std::path::PathBuf;
use std::sync::mpsc;

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;
use daruda_store::observability::system_info::redact_home;
use notify::RecursiveMode;

/// One status-file change.
#[derive(Clone, Debug)]
pub enum StatusEvent {
    /// File was created or modified — read it back and `update` the store.
    Changed(PathBuf),
    /// File was removed (typically `SessionEnd` via the hook handler).
    /// `key` is the filename stem (terminal ID, or a legacy session ID) so the store can drop the
    /// entry without re-reading the (now absent) file.
    Removed { key: String },
}

/// Classify a single notify event into zero or more [`StatusEvent`]s.
///
/// Handles `Remove` → `Removed` and `Create`/`Modify` → `Changed` for `.json`
/// files. All other event kinds (including unclassified FSEvents noise) are
/// silently skipped; rescan recovery is handled upstream by
/// [`crate::watchers::dir::spawn_dir_watcher`].
fn classify_status_event(event: &notify::Event) -> Vec<StatusEvent> {
    use notify::EventKind;

    let is_remove = matches!(event.kind, EventKind::Remove(_));
    let is_change = matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_));
    if !is_remove && !is_change {
        return vec![];
    }

    let mut out = Vec::new();
    for path in event.paths.iter() {
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let item = if is_remove {
            let key = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            StatusEvent::Removed { key }
        } else {
            StatusEvent::Changed(path.clone())
        };
        out.push(item);
    }
    out
}

/// Enumerate all `.json` files in `dir` and emit a [`StatusEvent::Changed`]
/// for each. Called on FSEvents rescan (sleep/wake) to recover lost events.
/// Returns an empty vec on any `read_dir` error.
fn enumerate_status_dir(dir: &std::path::Path) -> Vec<StatusEvent> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? == "json" {
                Some(StatusEvent::Changed(path))
            } else {
                None
            }
        })
        .collect()
}

/// Start watching `dir`. Creates the directory if missing so the
/// notify backend has something to subscribe to. Returns the event
/// receiver plus a [`crate::watchers::dir::DirWatcher`] handle that the caller
/// must keep alive for as long as it wants events (this watcher is app-global,
/// so the caller parks the handle for the process lifetime).
///
/// On FSEvents rescan events (sleep/wake), the directory is re-enumerated via
/// [`enumerate_status_dir`] so events lost during the gap are recovered.
pub fn spawn_status_watcher(
    dir: PathBuf,
) -> (
    mpsc::Receiver<StatusEvent>,
    crate::watchers::dir::DirWatcher,
) {
    // Ensure the directory exists; otherwise notify has nothing to
    // watch and the user's first hook write would race against the
    // watcher startup.
    if let Err(e) = std::fs::create_dir_all(&dir) {
        LogWriter::log(
            ErrorReport::new("hooks watcher mkdir failed")
                .severity(ErrorSeverity::Warning)
                .from_error(&e)
                .at(file!(), line!())
                .with_context("path", redact_home(&dir))
                .dedup("hooks.watcher.mkdir")
                .build(),
        );
    }

    let anchors = [dir.clone()];
    crate::watchers::dir::spawn_dir_watcher(
        &anchors,
        RecursiveMode::NonRecursive,
        classify_status_event,
        move || enumerate_status_dir(&dir),
    )
}

#[cfg(test)]
mod tests;
