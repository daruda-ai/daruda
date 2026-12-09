use std::time::Instant;

use daruda_github::availability::BackoffReason;
use daruda_github::{CheckRollup, GITHUB_HOST, PrState, PrSummary};

use super::*;

fn repo(host: &str) -> Option<RepoId> {
    Some(RepoId::new(host, "o", "r"))
}

fn link() -> PrLink {
    PrLink {
        repo: repo(GITHUB_HOST).unwrap(),
        pr: PrSummary {
            number: 1,
            url: String::new(),
            title: String::new(),
            state: PrState::Open,
            head_branch: "feat".into(),
            cross_repo: false,
            checks: CheckRollup::None,
            failed: Vec::new(),
            review: None,
            updated_at: String::new(),
        },
    }
}

/// `(label, enabled, repo, availability, lookup, expected)`.
type Case = (
    &'static str,
    bool,
    Option<RepoId>,
    GhAvailability,
    PrLookup,
    PrStrip,
);

#[test]
fn the_strip_shows_only_what_is_worth_saying() {
    use GhAvailability::*;
    let backoff = Backoff {
        until: Instant::now(),
        reason: BackoffReason::Transient,
        resume: daruda_github::availability::Resume::Estimated,
    };
    let gh = GITHUB_HOST;
    let cases: Vec<Case> = vec![
        (
            "off",
            false,
            repo(gh),
            Ready,
            PrLookup::Linked(Box::new(link())),
            PrStrip::Hidden,
        ),
        (
            "no push target",
            true,
            None,
            Ready,
            PrLookup::NoPr,
            PrStrip::Hidden,
        ),
        (
            "not asked yet",
            true,
            repo(gh),
            Unknown,
            PrLookup::Unknown,
            PrStrip::Hidden,
        ),
        (
            "gh missing",
            true,
            repo(gh),
            Missing,
            PrLookup::Unknown,
            PrStrip::Missing { host: gh.into() },
        ),
        (
            "logged out",
            true,
            repo(gh),
            LoggedOut,
            PrLookup::Unknown,
            PrStrip::LoggedOut { host: gh.into() },
        ),
        (
            "another host without gh login",
            true,
            repo("gitlab.com"),
            LoggedOut,
            PrLookup::Unknown,
            PrStrip::Hidden,
        ),
        (
            "another host gh knows",
            true,
            repo("ghe.corp"),
            Ready,
            PrLookup::NoPr,
            PrStrip::NoPr,
        ),
        (
            "no PR yet",
            true,
            repo(gh),
            Ready,
            PrLookup::NoPr,
            PrStrip::NoPr,
        ),
        (
            "untied and still open: tie it again, no Create PR",
            true,
            repo(gh),
            Ready,
            PrLookup::Untied(7),
            PrStrip::Untied { number: 7 },
        ),
        (
            "not answered yet: no Create PR",
            true,
            repo(gh),
            Ready,
            PrLookup::Unknown,
            PrStrip::Hidden,
        ),
        (
            "the default branch has no PR to create",
            true,
            repo(gh),
            Ready,
            PrLookup::DefaultBranch,
            PrStrip::Hidden,
        ),
        (
            "linked",
            true,
            repo(gh),
            Ready,
            PrLookup::Linked(Box::new(link())),
            PrStrip::Linked(link()),
        ),
        (
            "a pause keeps the last link",
            true,
            repo(gh),
            backoff,
            PrLookup::Linked(Box::new(link())),
            PrStrip::Linked(link()),
        ),
    ];
    for (label, enabled, repo, availability, lookup, expected) in cases {
        assert_eq!(
            answered_strip(enabled, repo, availability, &lookup),
            expected,
            "{label}"
        );
    }
}

/// A pull request created for the lane, not linked yet: opened rather
/// than created again, and only on the branch it was made for.
#[test]
fn a_created_pull_request_holds_create_until_linked() {
    let created = crate::workspace::github_ops::lane_pr::CreatedPr::of(
        "https://github.com/o/r/pull/9".into(),
        "feat",
    )
    .unwrap();
    let named = PendingPr::Named(created.clone());
    let unnamed = PendingPr::Unnamed {
        head: "feat".into(),
    };
    let ready = GhAvailability::Ready;
    // (label, lookup, pending, head, expected)
    let cases = [
        (
            "named, unlisted: open it",
            PrLookup::NoPr,
            Some(&named),
            Some("feat"),
            PrStrip::Created(created.clone()),
        ),
        (
            "named, untied one listed: open the new one",
            PrLookup::Untied(3),
            Some(&named),
            Some("feat"),
            PrStrip::Created(created.clone()),
        ),
        (
            "named, another branch now: create there",
            PrLookup::NoPr,
            Some(&named),
            Some("other"),
            PrStrip::NoPr,
        ),
        (
            "unnamed: hold Create PR",
            PrLookup::NoPr,
            Some(&unnamed),
            Some("feat"),
            PrStrip::Awaiting,
        ),
        (
            "unnamed, another branch now: create there",
            PrLookup::NoPr,
            Some(&unnamed),
            Some("other"),
            PrStrip::NoPr,
        ),
        (
            "named is the untied one: tie it again",
            PrLookup::Untied(9),
            Some(&named),
            Some("feat"),
            PrStrip::Untied { number: 9 },
        ),
        (
            "linked: the link wins",
            PrLookup::Linked(Box::new(link())),
            Some(&named),
            Some("feat"),
            PrStrip::Linked(link()),
        ),
        (
            "nothing created",
            PrLookup::NoPr,
            None,
            Some("feat"),
            PrStrip::NoPr,
        ),
    ];
    for (label, lookup, pending, head, expected) in cases {
        let facts = StripFacts {
            enabled: true,
            availability: ready,
            lookup: &lookup,
            pending,
            head,
        };
        assert_eq!(strip_for(repo(GITHUB_HOST), facts), expected, "{label}");
    }
}
