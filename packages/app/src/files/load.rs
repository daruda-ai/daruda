//! Blocking directory read for the file tree — one `LoadedEntry` per direct
//! child. Never follows symlinks (`lstat`): a symlinked dir reports
//! `is_symlink = true` / `is_dir = false` and surfaces as a clickable leaf.
//! Per-entry errors are skipped; only failure to open the dir propagates.
//! Run on `cx.background_executor()` — it blocks for the whole `read_dir`.

use std::fs;
use std::io;
use std::path::Path;

use super::tree::{EntryKind, FileTreeError, LoadedEntry};

/// OS and editor noise files that are never useful in a project file tree.
/// Excluded at load time regardless of the "show hidden files" toggle.
/// Matches Zed's `file_scan_exclusions` defaults for the same names.
const ALWAYS_EXCLUDED_NAMES: &[&str] = &[
    ".DS_Store",   // macOS extended-attribute metadata sidecar
    "Thumbs.db",   // Windows thumbnail cache
    "desktop.ini", // Windows folder display settings
    ".localized",  // macOS folder-name localization marker
];

pub fn load_dir(abs_path: &Path) -> Result<Vec<LoadedEntry>, FileTreeError> {
    let read = fs::read_dir(abs_path).map_err(map_open_error)?;

    let mut out: Vec<LoadedEntry> = Vec::with_capacity(64);
    for entry in read {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        let name = match entry.file_name().into_string() {
            Ok(n) => n,
            Err(_) => continue, // non-UTF-8 names — rare on macOS, skip
        };
        if ALWAYS_EXCLUDED_NAMES.contains(&name.as_str()) {
            continue;
        }
        let is_symlink = file_type.is_symlink();
        let is_dir = file_type.is_dir();
        let kind = if is_dir {
            EntryKind::UnloadedDir
        } else {
            EntryKind::File
        };
        out.push(LoadedEntry {
            name,
            kind,
            is_symlink,
        });
    }
    Ok(out)
}

fn map_open_error(e: io::Error) -> FileTreeError {
    match e.kind() {
        io::ErrorKind::NotFound => FileTreeError::NotFound,
        io::ErrorKind::PermissionDenied => FileTreeError::PermissionDenied,
        io::ErrorKind::NotADirectory => FileTreeError::NotADir,
        _ => FileTreeError::Io(e),
    }
}

#[cfg(test)]
mod tests;
