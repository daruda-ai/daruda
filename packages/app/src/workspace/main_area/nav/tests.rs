use super::*;
use crate::workspace::main_area::pane_tree::{PaneLayout, SplitDirection, collect_pane_rects};

fn split(dir: SplitDirection, children: Vec<PaneLayout>) -> PaneLayout {
    PaneLayout::new_split(dir, children)
}
fn leaf(id: PaneId) -> PaneLayout {
    PaneLayout::Pane(id)
}

fn rects_of(layout: &PaneLayout) -> Vec<PaneRect> {
    let mut out = Vec::new();
    collect_pane_rects(layout, 0.0, 0.0, 800.0, 600.0, &mut out);
    out
}

#[test]
fn left_right_in_h_split() {
    // [1 | 2 | 3]
    let layout = split(
        SplitDirection::Horizontal,
        vec![leaf(PaneId(1)), leaf(PaneId(2)), leaf(PaneId(3))],
    );
    let rects = rects_of(&layout);
    let act = HashMap::new();
    assert_eq!(
        pane_in_direction(&rects, PaneId(2), NavDirection::Left, &act),
        Some(1.into())
    );
    assert_eq!(
        pane_in_direction(&rects, PaneId(2), NavDirection::Right, &act),
        Some(3.into())
    );
    assert_eq!(
        pane_in_direction(&rects, PaneId(1), NavDirection::Left, &act),
        None
    );
    assert_eq!(
        pane_in_direction(&rects, PaneId(3), NavDirection::Right, &act),
        None
    );
}

#[test]
fn up_down_in_v_split() {
    let layout = split(
        SplitDirection::Vertical,
        vec![leaf(PaneId(1)), leaf(PaneId(2)), leaf(PaneId(3))],
    );
    let rects = rects_of(&layout);
    let act = HashMap::new();
    assert_eq!(
        pane_in_direction(&rects, PaneId(2), NavDirection::Up, &act),
        Some(1.into())
    );
    assert_eq!(
        pane_in_direction(&rects, PaneId(2), NavDirection::Down, &act),
        Some(3.into())
    );
}

#[test]
fn adjacency_skips_far_pane() {
    // [1 | 2 | 3] — from 1, Right should pick 2 (not 3, which is farther).
    let layout = split(
        SplitDirection::Horizontal,
        vec![leaf(PaneId(1)), leaf(PaneId(2)), leaf(PaneId(3))],
    );
    let rects = rects_of(&layout);
    let act = HashMap::new();
    assert_eq!(
        pane_in_direction(&rects, PaneId(1), NavDirection::Right, &act),
        Some(2.into())
    );
}

#[test]
fn nested_layout_navigation() {
    // Horizontal: [1 | V[2/3]]
    // From 1 → Right → either 2 or 3 (both adjacent). Activity breaks tie.
    let layout = split(
        SplitDirection::Horizontal,
        vec![
            leaf(PaneId(1)),
            split(
                SplitDirection::Vertical,
                vec![leaf(PaneId(2)), leaf(PaneId(3))],
            ),
        ],
    );
    let rects = rects_of(&layout);
    let mut act = HashMap::new();
    act.insert(PaneId(3), 5);
    act.insert(PaneId(2), 1);
    assert_eq!(
        pane_in_direction(&rects, 1.into(), NavDirection::Right, &act),
        Some(3.into())
    );
    // From 2 → Down → 3
    assert_eq!(
        pane_in_direction(&rects, 2.into(), NavDirection::Down, &act),
        Some(3.into())
    );
    // From 3 → Left → 1
    assert_eq!(
        pane_in_direction(&rects, 3.into(), NavDirection::Left, &act),
        Some(1.into())
    );
}

#[test]
fn no_neighbor_returns_none() {
    let layout = leaf(PaneId(1));
    let rects = rects_of(&layout);
    let act = HashMap::new();
    assert_eq!(
        pane_in_direction(&rects, PaneId(1), NavDirection::Right, &act),
        None
    );
}
