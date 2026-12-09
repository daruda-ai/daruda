use super::*;

fn edge(from: &str, to: &str) -> GraphEdge {
    GraphEdge {
        from: from.into(),
        to: to.into(),
    }
}

/// The one assertion this module exists for. `design`'s output into
/// `build`'s input means `build` has `deps: [design]` — **not** the other
/// way round. `daruda_flow::authoring::connect` writes the `GraphEdge` this
/// returns, and that crate's own test carries the same claim to the file.
#[test]
fn a_line_out_of_one_card_and_into_another_is_the_second_ones_dep() {
    let dep = dep_from_edge(&"design".into(), &"build".into());
    assert_eq!(
        dep.to, "build",
        "the dep is recorded on the card drawn into"
    );
    assert_eq!(dep.from, "design", "and it names the card drawn out of");
}

#[test]
fn drawing_it_the_other_way_says_the_other_thing() {
    assert_ne!(
        dep_from_edge(&"design".into(), &"build".into()),
        dep_from_edge(&"build".into(), &"design".into()),
        "a reversed drag is a different dependency, not the same one"
    );
}

/// The companion is opaque here — a number stands in for the canvas edge
/// id the real caller passes, which is the point: this module does not
/// know what it is carrying.
fn drawn(edges: &[(u8, GraphEdge)]) -> Vec<(u8, GraphEdge)> {
    edges.to_vec()
}

#[test]
fn an_edge_the_file_does_not_have_is_the_one_to_write() {
    let deps = vec![edge("design", "build")];
    let canvas = drawn(&[(1, edge("design", "build")), (2, edge("build", "ship"))]);
    assert_eq!(
        unrecorded(&canvas, &deps),
        Some((2, edge("build", "ship"))),
        "and it comes back with the id that drew it"
    );
}

#[test]
fn a_picture_that_agrees_with_the_file_is_nothing_to_do() {
    let deps = vec![edge("design", "build")];
    assert_eq!(
        unrecorded(&drawn(&[(1, edge("design", "build"))]), &deps),
        None
    );
    assert_eq!(
        unrecorded::<u8>(&[], &deps),
        None,
        "and neither is an empty one"
    );
}

#[test]
fn a_dependency_whose_line_is_gone_is_the_one_to_remove() {
    let deps = vec![edge("design", "build"), edge("build", "ship")];
    let still_drawn = drawn(&[(1, edge("design", "build"))]);
    assert_eq!(undrawn(&still_drawn, &deps), Some(edge("build", "ship")));
}

#[test]
fn a_picture_that_draws_every_dependency_removes_nothing() {
    let deps = vec![edge("design", "build")];
    assert_eq!(
        undrawn(&drawn(&[(1, edge("design", "build"))]), &deps),
        None
    );
    assert_eq!(undrawn::<u8>(&[], &[]), None);
}

/// The two directions answer independently, which is what lets one pass
/// hold both halves of the invariant.
#[test]
fn an_added_line_and_a_removed_one_are_separate_answers() {
    let deps = vec![edge("design", "build")];
    let canvas = drawn(&[(7, edge("build", "ship"))]);
    assert_eq!(unrecorded(&canvas, &deps), Some((7, edge("build", "ship"))));
    assert_eq!(undrawn(&canvas, &deps), Some(edge("design", "build")));
}

/// The reversal trap from the other side: a canvas holding the opposite
/// edge is a *difference*, not a match, so it would be written — which is
/// exactly why the direction is pinned above.
#[test]
fn a_reversed_edge_is_not_the_one_the_file_has() {
    let deps = vec![edge("design", "build")];
    assert_eq!(
        unrecorded(&drawn(&[(9, edge("build", "design"))]), &deps),
        Some((9, edge("build", "design")))
    );
}
