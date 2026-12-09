use super::*;

fn group(id: u64, tab_order: u32) -> GroupKey {
    GroupKey { id, tab_order }
}

fn project(group: Option<u64>, tab_order: u32) -> ProjectKey {
    ProjectKey { group, tab_order }
}

use TopRow::{Group as G, UngroupedProject as P};

/// A label, the groups and projects given, and the rows wanted.
type Case = (&'static str, Vec<GroupKey>, Vec<ProjectKey>, Vec<TopRow>);

#[test]
fn rows_follow_the_sidebar_order() {
    let cases: Vec<Case> = vec![
        ("nothing", vec![], vec![], vec![]),
        (
            "ungrouped projects by tab order, not input order",
            vec![],
            vec![project(None, 2), project(None, 0), project(None, 1)],
            vec![P(1), P(2), P(0)],
        ),
        (
            "groups and ungrouped projects interleave in one pool",
            vec![group(7, 1), group(8, 3)],
            vec![project(None, 0), project(None, 2), project(None, 4)],
            vec![
                P(0),
                G {
                    group: 0,
                    members: vec![],
                },
                P(1),
                G {
                    group: 1,
                    members: vec![],
                },
                P(2),
            ],
        ),
        (
            "a group's members follow their own tab order",
            vec![group(7, 0)],
            vec![
                project(Some(7), 5),
                project(Some(7), 1),
                project(Some(7), 3),
            ],
            vec![G {
                group: 0,
                members: vec![1, 2, 0],
            }],
        ),
        (
            "a member's tab order does not place it among the top rows",
            vec![group(7, 5)],
            vec![project(Some(7), 0), project(None, 1)],
            vec![
                P(1),
                G {
                    group: 0,
                    members: vec![0],
                },
            ],
        ),
        (
            "on a tie a group leads an ungrouped project, then input order",
            vec![group(8, 1), group(7, 1)],
            vec![project(None, 1), project(None, 1)],
            vec![
                G {
                    group: 0,
                    members: vec![],
                },
                G {
                    group: 1,
                    members: vec![],
                },
                P(0),
                P(1),
            ],
        ),
        (
            "tied members keep input order",
            vec![group(7, 0)],
            vec![project(Some(7), 2), project(Some(7), 2)],
            vec![G {
                group: 0,
                members: vec![0, 1],
            }],
        ),
        (
            "an empty group keeps its row",
            vec![group(7, 0), group(8, 1)],
            vec![project(Some(8), 0)],
            vec![
                G {
                    group: 0,
                    members: vec![],
                },
                G {
                    group: 1,
                    members: vec![0],
                },
            ],
        ),
        (
            "a project naming no known group is shown nowhere",
            vec![group(7, 0)],
            vec![project(Some(9), 0), project(None, 1)],
            vec![
                G {
                    group: 0,
                    members: vec![],
                },
                P(1),
            ],
        ),
    ];
    for (label, groups, projects, want) in cases {
        assert_eq!(arrange(&groups, &projects), want, "{label}");
    }
}
