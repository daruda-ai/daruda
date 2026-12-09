//! Moving a node's evidence aside the moment it stops being live — because
//! it failed, or because a cancel interrupted it. Two things depend on this
//! happening before anything else runs: a half-written output must not be
//! mistaken for a good one, and a repair prompt has nothing to read if the
//! evidence is still live.

use crate::NodeId;
use std::path::{Path, PathBuf};

/// Why one node's evidence could not be put aside. Every variant carries
/// the path: the set can hold several nodes, so "archiving failed" without
/// one leaves the caller unable to say which member of it died.
#[derive(Debug)]
pub enum ArchiveError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A link is standing where the output belongs. Renaming it would file
    /// the link as evidence, and `{{attempts}}` then tells the next agent
    /// to read a path that resolves to whatever it points at.
    OutputIsLink { path: PathBuf },
}

impl ArchiveError {
    /// The scheduler reports paths, not archive internals, so every failure
    /// reaches it as an I/O one. A refusal has no `errno` and carries its
    /// reason in the message instead.
    pub fn into_io(self) -> (PathBuf, std::io::Error) {
        let message = self.to_string();
        match self {
            ArchiveError::Io { path, source } => (path, source),
            ArchiveError::OutputIsLink { path } => (
                path,
                std::io::Error::new(std::io::ErrorKind::InvalidInput, message),
            ),
        }
    }
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::Io { path, source } => {
                write!(f, "could not move {}: {source}", path.display())
            }
            ArchiveError::OutputIsLink { path } => {
                write!(f, "{} is a link, not evidence", path.display())
            }
        }
    }
}

/// Move each node's live output into `log_dir` under an attempt- and
/// evidence-stamped name and remove the original, then return every path a
/// repair or retry may read — the archived outputs followed by artifacts.
///
/// Called once, on the attempt that failed, for the whole invalidation set.
pub fn archive_attempt(
    log_dir: &Path,
    nodes: &[(NodeId, Option<PathBuf>)],
    attempt: u32,
    evidence_seq: u32,
    artifacts: &[PathBuf],
) -> Result<Vec<PathBuf>, ArchiveError> {
    std::fs::create_dir_all(log_dir).map_err(|source| ArchiveError::Io {
        path: log_dir.to_path_buf(),
        source,
    })?;
    let mut archived = Vec::with_capacity(nodes.len() + artifacts.len());

    for (id, output) in nodes {
        let Some(output) = output else { continue };
        let stamp = format!("attempt-{attempt}.evidence-{evidence_seq}");
        if let Some(destination) = move_aside(log_dir, id, &stamp, output)? {
            archived.push(destination);
        }
    }

    archived.extend(artifacts.iter().cloned());
    Ok(archived)
}

/// What tells one stopped output's archive name from another's when the
/// plain `<id>.canceled` name is already taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelStamp {
    /// A live cancel: the interrupted attempt's evidence number.
    Evidence(u32),
    /// A resume sweeping what a dead process left: that resume's count.
    Resume(u32),
}

/// Move the output of the node a cancel interrupted. Distinct from
/// `archive_attempt` in its naming only: a cancel has no attempt number
/// worth recording — nothing will retry it.
///
/// `None` when the node wrote nothing: there is then nothing to move, and
/// that is not an error. Never overwrites an earlier cancel's evidence.
pub fn archive_canceled(
    log_dir: &Path,
    node: &NodeId,
    output: &Path,
    stamp: CancelStamp,
) -> Result<Option<PathBuf>, ArchiveError> {
    std::fs::create_dir_all(log_dir).map_err(|source| ArchiveError::Io {
        path: log_dir.to_path_buf(),
        source,
    })?;
    let plain = "canceled";
    let taken = log_dir.join(archive_name(node, plain, output));
    if std::fs::symlink_metadata(&taken).is_err() {
        return move_aside(log_dir, node, plain, output);
    }
    let stamp = match stamp {
        CancelStamp::Evidence(seq) => format!("evidence-{seq}.canceled"),
        CancelStamp::Resume(count) => format!("resume-{count}.canceled"),
    };
    move_aside(log_dir, node, &stamp, output)
}

pub(crate) fn archive_name(id: &NodeId, stamp: &str, output: &Path) -> String {
    match output.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{id}.{stamp}.{ext}"),
        None => format!("{id}.{stamp}"),
    }
}

/// Rename `output` into `log_dir` under `<id>.<stamp>[.<ext>]`, or `None`
/// when there is no file there to move. The stamp is the only thing the two
/// callers disagree about.
fn move_aside(
    log_dir: &Path,
    id: &NodeId,
    stamp: &str,
    output: &Path,
) -> Result<Option<PathBuf>, ArchiveError> {
    // Asked without following links: a link here is neither a file to move
    // nor an absence to skip over quietly, and `is_file` cannot tell the
    // three apart.
    match std::fs::symlink_metadata(output) {
        // Nothing was written, which is not an error.
        Err(_) => return Ok(None),
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(ArchiveError::OutputIsLink {
                path: output.to_path_buf(),
            });
        }
        Ok(meta) if !meta.is_file() => return Ok(None),
        Ok(_) => {}
    }
    let name = archive_name(id, stamp, output);
    // The name is built from a node id, so this function's reach depends
    // on a rule enforced elsewhere. `validate` rejects an id that is not
    // a plain filename; refusing here too keeps a caller that skipped it
    // from renaming an output to wherever the id points.
    if Path::new(&name).components().count() != 1 {
        return Err(ArchiveError::Io {
            path: output.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("`{id}` is not a usable archive name"),
            ),
        });
    }
    let destination = log_dir.join(name);
    // `rename` replaces silently on Unix; an archive is evidence, so a name
    // already in use is refused rather than written over.
    if std::fs::symlink_metadata(&destination).is_ok() {
        return Err(ArchiveError::Io {
            path: destination,
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "an archived file already has this name",
            ),
        });
    }
    // `rename` keeps the bytes and clears the live path in one step, so
    // there is no window where both exist.
    std::fs::rename(output, &destination).map_err(|source| ArchiveError::Io {
        path: output.to_path_buf(),
        source,
    })?;
    Ok(Some(destination))
}

#[cfg(test)]
mod tests;
