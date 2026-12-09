//! How a lane is tied to its pull request: decided once, from where its
//! branch pushes and what the user decided for its worktree. Everything
//! that asks which pull request a lane works on, why, or whether it may be
//! tied to another reads this, so the order (review mark, then the user's
//! choice, then the branch name) lives in one place.

use daruda_github::RepoId;
use daruda_github::link::ReviewMark;
use daruda_github::remote_parse::parse_remote;
use daruda_store::pr_links::WorktreeLinks;

use crate::github::PrSubject;
use crate::github::links::{Source, pr_key};
use crate::lane::git::PushTarget;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) enum LaneLink {
    /// A review branch whose mark daruda cannot read: nothing is asked for
    /// it, and it is not tied to another pull request either.
    UnreadableReview,
    /// A review branch: the pull request its mark names.
    Review { repo: RepoId, number: u64 },
    /// The pull request the user chose for the worktree's branch, and
    /// the branch's name when it pushes to that repository: once the
    /// chosen one is closed or merged, an open one the branch heads there
    /// is the lane's instead.
    Chosen {
        repo: RepoId,
        number: u64,
        branch: Option<String>,
    },
    /// Whichever pull request the pushed branch heads in `repo`.
    Branch { repo: RepoId, branch: String },
}

impl LaneLink {
    /// `None` without a push target, or for a branch left to its name that
    /// pushes somewhere other than a GitHub-shaped remote.
    pub(in crate::workspace) fn resolve(
        push: Option<&PushTarget>,
        links: Option<&WorktreeLinks>,
    ) -> Option<Self> {
        let push = push?;
        if let Some(raw) = push.review.as_deref() {
            return Some(match ReviewMark::parse(raw) {
                Some(mark) => Self::Review {
                    repo: mark.repo,
                    number: mark.number,
                },
                None => Self::UnreadableReview,
            });
        }
        if let Some(chosen) = links.and_then(|links| links.chosen.as_ref()) {
            let (repo, number) = pr_key(chosen);
            // Another repository's branch of the same name is not this one.
            let branch =
                (parse_remote(&push.url).as_ref() == Some(&repo)).then(|| push.branch.clone());
            return Some(Self::Chosen {
                repo,
                number,
                branch,
            });
        }
        Some(Self::Branch {
            repo: parse_remote(&push.url)?,
            branch: push.branch.clone(),
        })
    }

    /// What the poller is asked for the lane. A review's or a chosen pull
    /// request is asked for by number: its head need not be this branch's
    /// name, or even in this repository.
    pub(in crate::workspace) fn subject(&self) -> Option<(RepoId, PrSubject)> {
        match self {
            Self::UnreadableReview => None,
            Self::Review { repo, number } => Some((repo.clone(), PrSubject::Number(*number))),
            Self::Chosen {
                repo,
                number,
                branch,
            } => Some((
                repo.clone(),
                PrSubject::Chosen {
                    number: *number,
                    branch: branch.clone(),
                },
            )),
            Self::Branch { repo, branch } => {
                Some((repo.clone(), PrSubject::Branch(branch.clone())))
            }
        }
    }

    /// The pull request known before GitHub answers: one named by number.
    pub(in crate::workspace) fn known_key(&self) -> Option<(RepoId, u64)> {
        match self {
            Self::Review { repo, number } | Self::Chosen { repo, number, .. } => {
                Some((repo.clone(), *number))
            }
            Self::UnreadableReview | Self::Branch { .. } => None,
        }
    }

    /// Why the lane is tied, given the pull request GitHub's answer tied
    /// it to: a chosen one closed since gives way to the branch's own.
    pub(in crate::workspace) fn source(&self, linked: Option<u64>) -> Option<Source> {
        match self {
            Self::UnreadableReview | Self::Review { .. } => Some(Source::Review),
            Self::Chosen { number, .. } if linked.is_none_or(|linked| linked == *number) => {
                Some(Source::Chosen)
            }
            Self::Chosen { .. } => Some(Source::Branch),
            Self::Branch { .. } => linked.map(|_| Source::Branch),
        }
    }

    /// A review worktree exists for the pull request it reviews: tying it to
    /// another, or untying it, would change nothing.
    pub(in crate::workspace) fn is_review(&self) -> bool {
        matches!(self, Self::UnreadableReview | Self::Review { .. })
    }
}

#[cfg(test)]
mod tests;
