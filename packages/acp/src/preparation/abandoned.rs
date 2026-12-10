//! Working directories left by a preparation whose process died before its
//! guards could remove them.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// How long a working directory may sit unchanged before it is taken for
/// abandoned. Far longer than any step of a preparation that is still owned:
/// each command is stopped after three minutes.
const ABANDONED_AFTER: Duration = Duration::from_secs(600);

/// Remove every directory directly under `directory` that is named with one
/// of `prefixes` and was last changed at least [`ABANDONED_AFTER`] ago.
///
/// The age is a heuristic, not proof that nothing writes there: a directory
/// only records changes to its direct entries. Callers therefore rely on
/// their own exclusion for live work and use this for what a dead process
/// left. Best-effort: what cannot be read or removed stays for the next call.
pub(crate) fn remove(directory: &Path, prefixes: &[&str], now: SystemTime) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !prefixes.iter().any(|prefix| name.starts_with(prefix)) {
            continue;
        }
        // `DirEntry::metadata` does not follow links, so a link is skipped.
        let abandoned = entry
            .metadata()
            .ok()
            .filter(fs::Metadata::is_dir)
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|idle| idle >= ABANDONED_AFTER);
        if abandoned {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests;
