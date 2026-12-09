use super::*;
use daruda_acp::{ToolKindView, ToolStatusView};

fn tool(id: &str, parent: Option<&str>) -> ChatItem {
    ChatItem::ToolCall(ToolCallItem {
        id: id.to_owned(),
        title: format!("Tool {id}"),
        kind: ToolKindView::Edit,
        tool_name: None,
        status: ToolStatusView::Completed,
        diffs: Vec::new(),
        output: Vec::new(),
        raw_input: None,
        locations: Vec::new(),
        parent_tool_id: parent.map(str::to_owned),
        exit: None,
    })
}

fn call(items: &[ChatItem], ix: usize) -> &ToolCallItem {
    match &items[ix] {
        ChatItem::ToolCall(tc) => tc,
        _ => panic!("not a tool call"),
    }
}

#[test]
fn a_present_parent_nests_the_child_and_a_dangling_one_does_not() {
    let items = [
        tool("a", None),
        tool("b", Some("a")),
        tool("c", Some("ghost")),
    ];
    let h = ToolHierarchy::build(&items);
    assert!(!h.is_nested_child(call(&items, 0)));
    assert!(h.is_nested_child(call(&items, 1)));
    assert!(
        !h.is_nested_child(call(&items, 2)),
        "a parent that is not in items leaves the child top-level"
    );
}

#[test]
fn owning_row_index_climbs_to_the_call_that_earns_a_row() {
    let items = [
        tool("a", None),
        tool("b", Some("a")),
        tool("c", Some("b")),
        tool("d", Some("ghost")),
    ];
    let h = ToolHierarchy::build(&items);
    assert_eq!(h.owning_row_index("c"), Some(0));
    assert_eq!(h.owning_row_index("a"), Some(0));
    assert_eq!(h.owning_row_index("d"), Some(3), "dangling parent → itself");
    assert_eq!(h.owning_row_index("ghost"), None, "not in items");
}

#[test]
fn owning_row_index_gives_up_on_a_cycle_instead_of_looping() {
    let items = [tool("x", Some("y")), tool("y", Some("x"))];
    let h = ToolHierarchy::build(&items);
    assert_eq!(h.owning_row_index("x"), None);
}

/// Everything `keeps` rejects is one block, and the walk does not look
/// under it: the card stops rendering there, so its subtree is already
/// gone with it and counting inside would report the same cut twice.
#[test]
fn a_rejected_node_counts_once_and_its_subtree_is_not_walked() {
    let items = [
        tool("root", None),
        tool("cut", Some("root")),
        tool("under-cut", Some("cut")),
        tool("deeper", Some("under-cut")),
    ];
    let h = ToolHierarchy::build(&items);
    assert_eq!(h.cut_below("root", |id| id != "cut"), 1);
}

/// The other half: a kept node is walked *through*, so a cut that only
/// appears a level down is still reported.
#[test]
fn a_kept_node_is_walked_through_to_the_cut_below_it() {
    let items = [
        tool("root", None),
        tool("kept", Some("root")),
        tool("cut-a", Some("kept")),
        tool("cut-b", Some("kept")),
    ];
    let h = ToolHierarchy::build(&items);
    assert_eq!(h.cut_below("root", |id| !id.starts_with("cut")), 2);
    assert_eq!(
        h.cut_below("root", |_| true),
        0,
        "nothing rejected, nothing counted"
    );
}

/// The count must name exactly the children a card would have rendered, and
/// the card stops recursing at the cap — so a cut past it is not a cut the
/// reveal could put back.
#[test]
fn the_downward_walk_stops_at_the_same_cap_the_card_does() {
    let mut items = vec![tool("n0", None)];
    for d in 1..=(SUBAGENT_NEST_DEPTH_CAP + 2) {
        items.push(tool(&format!("n{d}"), Some(&format!("n{}", d - 1))));
    }
    let h = ToolHierarchy::build(&items);
    let deepest_rendered = format!("n{SUBAGENT_NEST_DEPTH_CAP}");
    assert_eq!(h.cut_below("n0", |id| id != deepest_rendered), 1);
    let past_the_cap = format!("n{}", SUBAGENT_NEST_DEPTH_CAP + 1);
    assert_eq!(
        h.cut_below("n0", |id| id != past_the_cap),
        0,
        "one level further out is not on screen to begin with"
    );
}

#[test]
fn the_downward_walk_terminates_on_a_cyclic_link() {
    let items = [tool("x", Some("y")), tool("y", Some("x"))];
    let h = ToolHierarchy::build(&items);
    assert_eq!(h.cut_below("x", |_| true), 0);
    assert!(
        h.cut_below("x", |id| id != "y") > 0,
        "and still reports the cut"
    );
}

#[test]
fn the_ancestor_walk_stops_at_the_depth_cap() {
    let mut items = vec![tool("n0", None)];
    for d in 1..=(SUBAGENT_NEST_DEPTH_CAP + 2) {
        items.push(tool(&format!("n{d}"), Some(&format!("n{}", d - 1))));
    }
    let h = ToolHierarchy::build(&items);
    let leaf = format!("n{}", SUBAGENT_NEST_DEPTH_CAP + 2);
    let with_self: Vec<&str> = h.with_ancestors(&leaf).collect();
    assert_eq!(with_self.len(), SUBAGENT_NEST_DEPTH_CAP + 1);
    assert_eq!(with_self[0], leaf);
    let strict: Vec<&str> = h.ancestors(&leaf).collect();
    assert_eq!(strict.len(), SUBAGENT_NEST_DEPTH_CAP);
    assert_eq!(strict[0], format!("n{}", SUBAGENT_NEST_DEPTH_CAP + 1));
}

#[test]
fn the_ancestor_walk_terminates_on_a_self_parent() {
    let items = [tool("y", Some("y"))];
    let h = ToolHierarchy::build(&items);
    assert_eq!(
        h.ancestors("y").collect::<Vec<_>>().len(),
        SUBAGENT_NEST_DEPTH_CAP
    );
}

#[test]
fn a_dangling_ancestor_is_still_part_of_the_chain() {
    let items = [tool("a", Some("ghost"))];
    let h = ToolHierarchy::build(&items);
    assert_eq!(h.ancestors("a").collect::<Vec<_>>(), vec!["ghost"]);
}
