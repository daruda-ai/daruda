//! Graph edits on a flow file as written.

use daruda_flow::NodeId;
use daruda_flow::authoring::{
    LinkCandidates, connect, dependents_outside, disconnect, link_candidates, new_node,
    remove_node, rename_node,
};
use daruda_flow::parse::{FlowFile, GateFailFile, NodeKindFile, parse_flow_file};

const GATE_FLOW: &str = "\
version: 1
nodes:
  - id: build
    kind: agent
    output: build.md
    prompt: build it
  - id: check
    kind: command
    deps: [build]
    run: cargo test
    on_fail:
      repair:
        fix: fix the tests
        rerun: [build]
        max_attempts: 2
";

const INCLUDE_FLOW: &str = "\
version: 1
nodes:
  - id: build
    kind: agent
    output: build.md
    prompt: build it
  - id: review
    kind: include
    flow: pr-review
    deps: [build]
    inputs:
      notes: \"{{node.build.output}}\"
      focus: security
";

fn file(text: &str) -> FlowFile {
    parse_flow_file(text).expect("fixture parses")
}

fn ids(names: &[&str]) -> Vec<NodeId> {
    names.iter().map(|s| NodeId::from(*s)).collect()
}

/// A gate's `rerun` names nodes too, so a rename has to reach it.
#[test]
fn a_rename_reaches_a_gates_rerun_list() {
    let mut file = file(GATE_FLOW);
    rename_node(&mut file, &"build".into(), &"assemble".into());

    assert_eq!(file.nodes[0].id, "assemble");
    assert_eq!(file.nodes[1].deps, vec![NodeId::from("assemble")]);
    let NodeKindFile::Command {
        on_fail: GateFailFile::Repair { rerun, .. },
        ..
    } = &file.nodes[1].kind
    else {
        panic!("the gate still repairs");
    };
    assert_eq!(
        rerun,
        &vec![NodeId::from("assemble")],
        "the repair reruns the node under its new name"
    );
}

/// An include hands an earlier node's output on through `inputs`, so a
/// rename has to reach it there, and leave the include an include.
#[test]
fn a_rename_reaches_an_includes_inputs() {
    let mut file = file(INCLUDE_FLOW);
    rename_node(&mut file, &"build".into(), &"assemble".into());

    assert_eq!(file.nodes[1].deps, vec![NodeId::from("assemble")]);
    let NodeKindFile::Include { flow, inputs, .. } = &file.nodes[1].kind else {
        panic!("the include is still an include");
    };
    assert_eq!(flow, "pr-review");
    assert_eq!(
        inputs.get("notes"),
        Some(&daruda_flow::input::InputValue::Text(
            "{{node.assemble.output}}".to_string()
        ))
    );
    assert_eq!(
        inputs.get("focus"),
        Some(&daruda_flow::input::InputValue::Text(
            "security".to_string()
        ))
    );
}

#[test]
fn renaming_a_node_that_is_gone_changes_nothing() {
    let mut file = file(GATE_FLOW);
    let before = file.clone();
    rename_node(&mut file, &"nobody".into(), &"x".into());
    assert_eq!(file, before);
}

#[test]
fn a_new_node_takes_the_first_name_the_file_does_not_have() {
    let mut file = file(GATE_FLOW);
    assert_eq!(new_node(&mut file, Some(&"check".into())), "node-1");
    assert_eq!(new_node(&mut file, None), "node-2");
    // A deletion frees the name again rather than the counter marching on.
    remove_node(&mut file, &"node-1".into());
    assert_eq!(new_node(&mut file, None), "node-1");
}

#[test]
fn a_new_node_is_chained_after_the_one_it_was_added_from() {
    let mut file = file(GATE_FLOW);
    let id = new_node(&mut file, Some(&"check".into()));
    let added = file.nodes.last().expect("it was added");
    assert_eq!(added.id, id);
    assert_eq!(added.deps, vec![NodeId::from("check")]);
}

/// The direction, carried through to the file: a line out of `check` and into
/// `build` means `build.deps += check` — and `check` gains nothing.
#[test]
fn a_connection_is_recorded_on_the_node_it_was_drawn_into() {
    let mut file = file(GATE_FLOW);
    connect(&mut file, &"check".into(), &"build".into());

    let build = file.nodes.iter().find(|n| n.id == "build").expect("build");
    assert_eq!(build.deps, vec![NodeId::from("check")]);
    let check = file.nodes.iter().find(|n| n.id == "check").expect("check");
    assert_eq!(
        check.deps,
        vec![NodeId::from("build")],
        "the node drawn out of keeps the deps it had and gains none"
    );
}

#[test]
fn connecting_what_is_already_connected_changes_nothing() {
    let mut file = file(GATE_FLOW);
    let before = file.clone();
    connect(&mut file, &"build".into(), &"check".into());
    assert_eq!(file, before, "`check` already runs after `build`");
}

/// The picture the line was drawn on can be out of date by the time the
/// write lands — a node that left is not an error, it is nothing to do.
#[test]
fn connecting_to_a_node_that_is_gone_changes_nothing() {
    let mut file = file(GATE_FLOW);
    let before = file.clone();
    connect(&mut file, &"build".into(), &"drawing".into());
    assert_eq!(file, before);
}

/// Removing the line out of `check` and into `build` takes `check` out of
/// **`build`'s** deps — and leaves `check`'s own deps alone.
#[test]
fn a_disconnection_is_taken_off_the_node_it_was_drawn_into() {
    let mut file = file(GATE_FLOW);
    connect(&mut file, &"check".into(), &"build".into());
    disconnect(&mut file, &"check".into(), &"build".into());

    let build = file.nodes.iter().find(|n| n.id == "build").expect("build");
    assert!(build.deps.is_empty(), "the dep that was added is gone");
    let check = file.nodes.iter().find(|n| n.id == "check").expect("check");
    assert_eq!(
        check.deps,
        vec![NodeId::from("build")],
        "and the one the fixture came with is untouched"
    );
}

#[test]
fn disconnecting_what_was_never_connected_changes_nothing() {
    let mut file = file(GATE_FLOW);
    let before = file.clone();
    disconnect(&mut file, &"check".into(), &"build".into());
    assert_eq!(file, before, "`build` never waited for `check`");
}

/// The reverse of the same pair is a different dependency — removing it
/// must not take the real one with it.
#[test]
fn disconnecting_the_other_direction_leaves_the_real_one() {
    let mut file = file(GATE_FLOW);
    disconnect(&mut file, &"check".into(), &"build".into());
    let check = file.nodes.iter().find(|n| n.id == "check").expect("check");
    assert_eq!(
        check.deps,
        vec![NodeId::from("build")],
        "`check` still runs after `build`"
    );
}

/// A deletion is a rename's mirror: the name goes out of every place that
/// held it, or the flow stops loading.
#[test]
fn a_deletion_takes_the_mentions_of_it_along() {
    let mut file = file(GATE_FLOW);
    remove_node(&mut file, &"build".into());
    assert_eq!(file.nodes.len(), 1);
    assert!(file.nodes[0].deps.is_empty(), "the dep on it is gone");
    let NodeKindFile::Command {
        on_fail: GateFailFile::Repair { rerun, .. },
        ..
    } = &file.nodes[0].kind
    else {
        panic!("the gate still repairs");
    };
    assert!(rerun.is_empty(), "and so is the rerun root");
}

const FORK: &str = "\
version: 1
defaults:
  agent:
    id: claude
    mode: bypassPermissions
nodes:
  - id: n1
    kind: agent
    output: n1.md
    prompt: one
  - id: n2
    kind: agent
    deps: [n1]
    output: n2.md
    prompt: two
  - id: n3
    kind: agent
    deps: [n1, n2]
    output: n3.md
    prompt: three
  - id: n5
    kind: agent
    deps: [n1]
    output: n5.md
    prompt: five
  - id: n6
    kind: agent
    deps: [n5]
    output: n6.md
    prompt: six
";

#[test]
fn dependents_outside_counts_each_loser_once() {
    for (going, expected) in [
        // Two nodes in unrelated branches: each leaves its own dependent
        // behind, so the answer is two. Summing per-node and subtracting the
        // selection size said one.
        (&["n2", "n5"][..], 2),
        // A node that depends on *two* of the selection is one loser, not two.
        (&["n1", "n2"], 2),
        // A dependent that is going too is not a change left behind.
        (&["n5", "n6"], 0),
        // A node nothing runs after leaves nobody.
        (&["n6"], 0),
    ] {
        assert_eq!(
            dependents_outside(&file(FORK), &ids(going)),
            expected,
            "{going:?}"
        );
    }
}

#[test]
fn dependencies_exclude_cycles_and_results_require_agent_ancestors() {
    let file = file(
        "version: 1\nnodes:\n  - id: a\n    kind: agent\n    prompt: hello\n    output: a.md\n  - id: b\n    deps: [a]\n    kind: command\n    run: echo ok\n  - id: c\n    deps: [b]\n    kind: agent\n    prompt: hello\n    output: c.md\n",
    );
    let LinkCandidates { deps, outputs } = link_candidates(&file, &"b".into(), &ids(&["a"]));
    assert!(deps.is_empty());
    assert_eq!(outputs, ids(&["a"]));
    let LinkCandidates { outputs, .. } = link_candidates(&file, &"c".into(), &ids(&["b"]));
    assert_eq!(outputs, ids(&["a"]));
}
