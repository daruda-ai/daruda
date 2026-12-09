//! Watcher for a repository's git directory.
//!
//! The file-tree watcher deliberately drops everything under `.git/`: a
//! status read used to rewrite `.git/index`, and forwarding that write
//! would have re-triggered the read it came from. That left the ops which
//! touch *only* the git dir — commit, fetch, push, branch switch, whether
//! run by daruda or by a terminal beside it — with no way to reach the UI.
//!
//! This watcher covers exactly that gap. It is safe now because
//! `lane::git::git_command` pins `--no-optional-locks` and the worktree
//! diffs run as plumbing (`diff-index`, `diff-files`), so daruda's own
//! reads do not write; what remains is a precise ignore list for the
//! paths git churns without changing what daruda shows.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use notify::Event;

/// Coalescing window for git-dir events. Wider than the file tree's, because
/// one user action rewrites several files here (a commit moves `index`, a ref
/// and a log) and the refresh is worth doing once. Anchored on the first event
/// of a burst so a steady stream — a rebase, a big fetch — cannot starve it.
const GIT_DIR_DEBOUNCE_WINDOW: Duration = Duration::from_millis(1000);

/// Which cached axis a git-dir change invalidates. Both can be true: a
/// branch switch moves `HEAD`, which changes the tracked branch *and*
/// what the working tree is compared against.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GitDirSignal {
    /// Branch, upstream, ahead/behind.
    pub refs: bool,
    /// Staged / unstaged file sets.
    pub worktree: bool,
}

/// Debounced git-dir event delivered to the workspace.
pub enum GitDirEvent {
    Changed(GitDirSignal),
    Error(String),
}

impl GitDirSignal {
    const REFS: Self = Self {
        refs: true,
        worktree: false,
    };
    const WORKTREE: Self = Self {
        refs: false,
        worktree: true,
    };
    const BOTH: Self = Self {
        refs: true,
        worktree: true,
    };

    pub fn is_empty(self) -> bool {
        !self.refs && !self.worktree
    }

    pub fn merge(&mut self, other: Self) {
        self.refs |= other.refs;
        self.worktree |= other.worktree;
    }
}

/// Top-level git-dir directories whose churn never changes what daruda
/// shows: object storage (the bulk of fetch and gc traffic), the reflog,
/// the LFS cache, and the fsmonitor daemon's socket. `worktrees` is here
/// for a different reason — a linked lane's own watcher covers it, and
/// reading it again from the common dir would fan one lane's staging out
/// across every lane of the repository.
const IGNORED_DIRS: [&str; 5] = ["objects", "logs", "lfs", "fsmonitor--daemon", "worktrees"];

/// Git-dir files rewritten by ops whose real effect lands elsewhere:
/// `FETCH_HEAD` on every fetch (the ref updates go to `refs/`), and the
/// editor scratch files a commit leaves behind.
const IGNORED_FILES: [&str; 3] = ["FETCH_HEAD", "COMMIT_EDITMSG", "MERGE_MSG"];

/// What a git-dir-relative path implies for the caches, or `None` when it
/// implies nothing.
///
/// Unknown names return [`GitDirSignal::BOTH`] on purpose: a stale panel is
/// worse than a spare refresh, and git gains files faster than this list does.
pub fn classify_git_path(rel: &Path) -> Option<GitDirSignal> {
    let mut components = rel.components();
    let first = components.next()?.as_os_str().to_str()?;
    let is_nested = components.next().is_some();

    if IGNORED_DIRS.contains(&first) {
        return None;
    }
    if !is_nested {
        if IGNORED_FILES.contains(&first) {
            return None;
        }
        // `index.lock`, `HEAD.lock`, … — the write that matters lands when
        // the lock is replaced by the real file.
        if first.ends_with(".lock") {
            return None;
        }
    }

    Some(match first {
        "refs" | "packed-refs" => GitDirSignal::REFS,
        "index" => GitDirSignal::WORKTREE,
        // Conflict and replay state: the panel renders conflicts from it.
        "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "rebase-merge" | "rebase-apply" => {
            GitDirSignal::WORKTREE
        }
        // `HEAD` moves on checkout and commit: a different branch and a
        // different baseline to diff the tree against.
        _ => GitDirSignal::BOTH,
    })
}

/// Owns the `notify::Watcher` over one git directory plus its debounce
/// thread. The watch stops when this struct is dropped.
pub struct GitDirWatcher {
    _watcher: super::watch_backend::WatchBackend,
    /// Receiver of coalesced signals. The `Workspace` polling task drains
    /// this on each tick.
    pub events_rx: mpsc::Receiver<GitDirEvent>,
}

impl GitDirWatcher {
    pub fn new(git_dir: PathBuf) -> Result<Self, notify::Error> {
        let (raw_tx, raw_rx) = mpsc::sync_channel::<Result<Event, String>>(256);
        let watcher = super::watch_backend::WatchBackend::new(git_dir.clone(), raw_tx)?;

        let (out_tx, out_rx) = mpsc::channel::<GitDirEvent>();
        std::thread::spawn(move || debounce_loop(&git_dir, raw_rx, out_tx));
        Ok(Self {
            _watcher: watcher,
            events_rx: out_rx,
        })
    }
}

fn debounce_loop(
    git_dir: &Path,
    raw_rx: mpsc::Receiver<Result<Event, String>>,
    out_tx: mpsc::Sender<GitDirEvent>,
) {
    super::debounce::debounce(
        raw_rx,
        GIT_DIR_DEBOUNCE_WINDOW,
        |signal: &mut GitDirSignal, event| signal.merge(signal_for(git_dir, &event)),
        |signal| {
            if !signal.is_empty() {
                let _ = out_tx.send(GitDirEvent::Changed(signal));
            }
        },
        |error| {
            let _ = out_tx.send(GitDirEvent::Error(error));
        },
    );
}

/// Merge every path in one event into a single signal. Paths outside
/// `git_dir` cannot be classified against it and are skipped.
fn signal_for(git_dir: &Path, ev: &Event) -> GitDirSignal {
    if ev.need_rescan() {
        return GitDirSignal::BOTH;
    }
    let mut signal = GitDirSignal::default();
    for path in &ev.paths {
        if let Ok(rel) = path.strip_prefix(git_dir)
            && let Some(one) = classify_git_path(rel)
        {
            signal.merge(one);
        }
    }
    signal
}

#[cfg(test)]
mod tests;
