use daruda_store::pr_links::PrRef;

use super::*;

fn push(review: Option<&str>) -> PushTarget {
    PushTarget {
        remote: "origin".into(),
        url: "git@github.com:o/r.git".into(),
        branch: "feat".into(),
        published: true,
        has_upstream: true,
        review: review.map(str::to_owned),
    }
}

fn chose(number: u64) -> WorktreeLinks {
    WorktreeLinks {
        worktree: "/w".into(),
        branch: "feat".into(),
        chosen: Some(PrRef {
            host: "github.com".into(),
            owner: "o".into(),
            name: "other".into(),
            number,
        }),
        suppressed: Vec::new(),
        history: Vec::new(),
    }
}

#[test]
fn a_review_mark_then_a_choice_then_the_branch_name_decide() {
    let repo = RepoId::new("github.com", "o", "r");
    let other = RepoId::new("github.com", "o", "other");
    let mut elsewhere = push(None);
    elsewhere.url = "/srv/git/r.git".into();
    // (label, push, links, expected)
    let cases = [
        ("no push target", None, None, None),
        (
            "a review mark wins over a choice",
            Some(push(Some("github.com/o/r#4"))),
            Some(chose(9)),
            Some(LaneLink::Review {
                repo: repo.clone(),
                number: 4,
            }),
        ),
        (
            "an unreadable mark is still a review",
            Some(push(Some("garbage"))),
            Some(chose(9)),
            Some(LaneLink::UnreadableReview),
        ),
        (
            "a choice wins over the branch name",
            Some(push(None)),
            Some(chose(9)),
            Some(LaneLink::Chosen {
                repo: other.clone(),
                number: 9,
                branch: None,
            }),
        ),
        (
            "a choice in the repository it pushes to also names the branch",
            Some(push(None)),
            Some(WorktreeLinks {
                chosen: Some(PrRef {
                    name: "r".into(),
                    ..chose(9).chosen.unwrap()
                }),
                ..chose(9)
            }),
            Some(LaneLink::Chosen {
                repo: repo.clone(),
                number: 9,
                branch: Some("feat".into()),
            }),
        ),
        (
            "the branch name",
            Some(push(None)),
            None,
            Some(LaneLink::Branch {
                repo: repo.clone(),
                branch: "feat".into(),
            }),
        ),
        (
            "a remote that names no repository",
            Some(elsewhere),
            None,
            None,
        ),
    ];
    for (label, push, links, expected) in cases {
        assert_eq!(
            LaneLink::resolve(push.as_ref(), links.as_ref()),
            expected,
            "{label}"
        );
    }
}

#[test]
fn each_tie_answers_what_is_asked_why_and_whether_it_moves() {
    let repo = RepoId::new("github.com", "o", "r");
    let review = LaneLink::Review {
        repo: repo.clone(),
        number: 4,
    };
    let chosen = LaneLink::Chosen {
        repo: repo.clone(),
        number: 9,
        branch: Some("feat".into()),
    };
    let branch = LaneLink::Branch {
        repo: repo.clone(),
        branch: "feat".into(),
    };
    assert_eq!(LaneLink::UnreadableReview.subject(), None, "nothing asked");
    assert_eq!(review.subject(), Some((repo.clone(), PrSubject::Number(4))));
    assert_eq!(
        chosen.subject(),
        Some((
            repo.clone(),
            PrSubject::Chosen {
                number: 9,
                branch: Some("feat".into())
            }
        ))
    );
    assert_eq!(
        branch.subject(),
        Some((repo.clone(), PrSubject::Branch("feat".into())))
    );
    assert_eq!(chosen.known_key(), Some((repo.clone(), 9)));
    assert_eq!(branch.known_key(), None, "known once GitHub answers");
    assert_eq!(branch.source(None), None);
    assert_eq!(branch.source(Some(3)), Some(Source::Branch));
    assert_eq!(
        chosen.source(None),
        Some(Source::Chosen),
        "before an answer"
    );
    assert_eq!(chosen.source(Some(9)), Some(Source::Chosen));
    assert_eq!(
        chosen.source(Some(12)),
        Some(Source::Branch),
        "the branch's own, once the chosen one closed"
    );
    assert_eq!(
        LaneLink::UnreadableReview.source(None),
        Some(Source::Review)
    );
    assert!(review.is_review() && LaneLink::UnreadableReview.is_review());
    assert!(!chosen.is_review() && !branch.is_review());
}
