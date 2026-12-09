//! The two git operation locks, and the only way to hold one.
//!
//! Every *mutating* git op is exclusive: a second click while one is running is
//! refused, not queued. Claim, release and spawn live together in
//! [`Workspace::spawn_locked_git_work`] so they cannot drift — a call path that
//! claimed by hand and then hit an early return before spawning would leave the
//! Git view's buttons inert for the rest of the run, with nothing left to
//! release the flag.
//!
//! Read-only refreshes are outside this: `git status` (`status`) and
//! `git log -1` (`history::enter_amend_mode`) run unlocked and guard themselves
//! where they need to, so holding a lock here never blocks the view catching up
//! with what a running op changed.

use daruda_store::project::LaneRef;
use gpui::Context;

use crate::workspace::Workspace;

/// Which class of git work a caller is claiming. Two locks rather than one
/// because a staging click and a fetch touch different git state, and the view
/// enables their buttons independently — sharing a lock would make either one
/// disable the other's affordance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::workspace) enum GitLock {
    /// `git add` / `restore` / `clean` — the index and the working tree.
    Index,
    /// commit / amend / push / pull / fetch / `init` — the repository.
    Repo,
}

/// Which of the two git locks this window holds.
///
/// Private: a lock is claimed and released by [`Workspace::with_git_lock`]
/// alone, and a bool every `impl Workspace` file could set would make the
/// duplicate-click refusal a convention rather than a rule. Read it through
/// [`Workspace::git_lock_held`].
#[derive(Default)]
pub(in crate::workspace) struct GitLocks {
    index: bool,
    repo: bool,
}

impl Workspace {
    /// Whether `lock` is held right now. For the callers that must refuse
    /// *before* doing something the claim cannot cover: every path that opens a
    /// confirm dialog, since its git work only starts a user decision later and
    /// a dialog for work that will be refused is worse than no dialog.
    pub(in crate::workspace) fn git_lock_held(&self, lock: GitLock) -> bool {
        match lock {
            GitLock::Index => self.git.locks.index,
            GitLock::Repo => self.git.locks.repo,
        }
    }

    fn set_git_lock(&mut self, lock: GitLock, held: bool, cx: &mut Context<Self>) {
        match lock {
            GitLock::Index => self.git.locks.index = held,
            GitLock::Repo => {
                self.git.locks.repo = held;
                // The commit button's disabled state mirrors this flag. Syncing
                // it here is what keeps the mirror to one update site — every
                // flip of the repo lock goes through this arm.
                self.sync_commit_buttons(cx);
            }
        }
    }

    /// Claim `lock`, run `bg` on the background executor, release the lock, run
    /// `on_result` on the foreground, then re-read whatever the op could have
    /// moved. A silent no-op when the lock is already held — that is the
    /// duplicate-click refusal.
    ///
    /// Invalidation rides on the claim rather than on each caller remembering:
    /// holding a lock *is* the declaration that this op writes to the
    /// repository, so which axes went stale follows from `lock` alone. It runs
    /// after `on_result` because an op can be what makes the lane git-backed in
    /// the first place (`git init`), and a refresh before that lands is a no-op.
    ///
    /// The release happens *before* `on_result`, which is where the pre-refactor
    /// code put it (`flag = false` was every continuation's first statement).
    /// Returns nothing on purpose: the task is detached here, so no caller can
    /// drop it and strand the lock held.
    pub(in crate::workspace) fn spawn_locked_git_work<T, E, F, G>(
        &mut self,
        lock: GitLock,
        target: LaneRef,
        cx: &mut Context<Self>,
        bg: F,
        on_result: G,
    ) where
        T: Send + 'static,
        E: Send + 'static,
        F: FnOnce() -> Result<T, E> + Send + 'static,
        G: FnOnce(&mut Self, Result<T, E>, &mut Context<Self>) + 'static,
    {
        if self.git_lock_held(lock) {
            return;
        }
        self.set_git_lock(lock, true, cx);
        // The buttons' disabled state is part of this frame's dock snapshot.
        cx.notify();
        crate::workspace::spawn_helpers::spawn_bg_work_and_mutate(cx, bg, move |ws, result, cx| {
            ws.set_git_lock(lock, false, cx);
            // An index op can fail half-applied (a batch that removed some
            // files before a later path failed), so its view is re-read either
            // way; a failed repo op moved nothing to re-read.
            let reread = result.is_ok() || matches!(lock, GitLock::Index);
            on_result(ws, result, cx);
            if reread {
                ws.invalidate_after_git_work(lock, target, cx);
            }
        })
        .detach();
    }

    /// Re-read the axes `lock` covers. An index op touches one lane's working
    /// tree; a repo op moves refs the whole repository shares, so every lane of
    /// it re-reads its tracking info — that is what keeps a sibling lane's
    /// ahead/behind badge honest after a fetch.
    fn invalidate_after_git_work(
        &mut self,
        lock: GitLock,
        target: LaneRef,
        cx: &mut Context<Self>,
    ) {
        match lock {
            GitLock::Index => self.refresh_worktree_status_manual(target, cx),
            GitLock::Repo => {
                self.refresh_worktree_status_manual(target, cx);
                self.refresh_tracking_across_repo(target.project, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests;
