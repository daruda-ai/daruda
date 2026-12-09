use super::*;

const TWO: &str = "\
version: 1
defaults:
  agent:
    id: claude
    mode: bypassPermissions
nodes:
  - id: design
    kind: agent
    output: design.md
    prompt: write a line
  - id: build
    kind: agent
    deps: [design]
    output: build.md
    prompt: build it
";

fn pinned(nodes: &[&str]) -> PinSet {
    let mut set = PinSet::default();
    set.toggle(&nodes.iter().map(|n| NodeId::from(*n)).collect::<Vec<_>>());
    set
}

#[test]
fn toggling_pins_then_unpins_the_same_nodes() {
    let mut set = PinSet::default();
    set.toggle(&["design".into()]);
    assert!(set.contains(&"design".into()));
    set.toggle(&["design".into()]);
    assert!(set.is_empty());
}

/// One button, and what it offers follows the selection rather than a mode
/// the person has to remember they are in.
#[test]
fn the_button_offers_the_direction_the_selection_is_not_already_in() {
    let none = PinSet::default();
    assert_eq!(none.action_for(Vec::new()), PinAction::Unavailable);
    assert_eq!(
        none.action_for(vec!["design".into()]),
        PinAction::Pin(vec!["design".into()])
    );
    assert_eq!(
        pinned(&["design"]).action_for(vec!["design".into()]),
        PinAction::Unpin(vec!["design".into()])
    );
    assert_eq!(
        pinned(&["design"]).action_for(vec!["design".into(), "build".into()]),
        PinAction::Pin(vec!["design".into(), "build".into()]),
        "one of the two is not pinned, so the press finishes the job"
    );
}

/// A marquee over a group where one is already pinned finishes the job.
/// Toggling each one separately would undo that one.
#[test]
fn a_half_pinned_group_becomes_wholly_pinned() {
    let mut set = pinned(&["design"]);
    set.toggle(&["design".into(), "build".into()]);
    assert_eq!(
        set.to_vec(),
        vec![NodeId::from("build"), NodeId::from("design")]
    );
}

/// The rule the feature lives on: editing one node must not cost the pin
/// on another, or every iteration starts by re-pinning everything.
#[test]
fn only_the_node_that_changed_loses_its_pin() {
    let edited = TWO.replace("build it", "build it twice");
    let kept = surviving(&pinned(&["design", "build"]), Some(TWO), &edited).kept;
    assert_eq!(kept.to_vec(), vec![NodeId::from("design")]);
}

/// The direction the old rule missed: `build` reads `design`'s output, so
/// rewriting `design` changes what `build` would produce without touching
/// a character of `build`. Keeping that pin reuses an output computed from
/// a design the run is about to replace.
#[test]
fn a_pin_does_not_outlive_an_edit_to_what_it_depends_on() {
    let edited = TWO.replace("write a line", "write three lines");
    let kept = surviving(&pinned(&["design", "build"]), Some(TWO), &edited).kept;
    assert!(
        kept.is_empty(),
        "design changed, so neither it nor build still holds: {:?}",
        kept.to_vec()
    );
}

/// And the direction that must keep working, or every iteration starts by
/// re-pinning: a sibling with no path to the pinned node costs it nothing.
#[test]
fn a_pin_outlives_an_edit_to_a_node_it_does_not_depend_on() {
    const FORK: &str = "\
version: 1
defaults:
  agent:
    id: claude
    mode: bypassPermissions
nodes:
  - id: design
    kind: agent
    output: design.md
    prompt: write a line
  - id: notes
    kind: agent
    output: notes.md
    prompt: take notes
";
    let edited = FORK.replace("take notes", "take better notes");
    let kept = surviving(&pinned(&["design"]), Some(FORK), &edited).kept;
    assert_eq!(kept.to_vec(), vec![NodeId::from("design")]);
}

#[test]
fn a_node_that_left_the_file_loses_its_pin() {
    let gone = TWO.replace(
            "  - id: build\n    kind: agent\n    deps: [design]\n    output: build.md\n    prompt: build it\n",
            "",
        );
    let kept = surviving(&pinned(&["design", "build"]), Some(TWO), &gone).kept;
    assert_eq!(kept.to_vec(), vec![NodeId::from("design")]);
}

/// Reformatting the file around a node is not a change to that node, and
/// the comparison is of the parsed node rather than of its bytes.
#[test]
fn a_node_that_reads_the_same_keeps_its_pin() {
    let moved = TWO.replace("version: 1\n", "version: 1\n# a comment\n");
    let kept = surviving(&pinned(&["design", "build"]), Some(TWO), &moved).kept;
    assert_eq!(
        kept.to_vec(),
        vec![NodeId::from("build"), NodeId::from("design")]
    );
}

/// A node states one axis and inherits the rest, so an edit to `defaults`
/// changes what every node would produce without changing any node's own
/// lines. Comparing nodes alone would keep pins that are no longer true.
#[test]
fn changing_what_every_node_inherits_clears_every_pin() {
    let other_agent = TWO.replace("id: claude", "id: codex");
    assert!(
        surviving(&pinned(&["design"]), Some(TWO), &other_agent)
            .kept
            .is_empty()
    );
}

/// Dropping a pin without saying why is how an iteration quietly pays for
/// a node again. Each of the three things that can change what a node
/// produces has to be told apart — and the upstream one has to *name* the
/// ancestor, which is what the closure walk already knows.
#[test]
fn a_dropped_pin_says_which_of_the_three_things_changed() {
    let own = TWO.replace("build it", "build it twice");
    assert_eq!(
        surviving(&pinned(&["build"]), Some(TWO), &own).dropped,
        vec![(NodeId::from("build"), PinDropped::NodeChanged)]
    );

    let upstream = TWO.replace("write a line", "write three lines");
    assert_eq!(
        surviving(&pinned(&["build"]), Some(TWO), &upstream).dropped,
        vec![(
            NodeId::from("build"),
            PinDropped::UpstreamChanged {
                node: NodeId::from("design"),
            }
        )],
        "the ancestor is named, not just blamed"
    );

    let inherited = TWO.replace("id: claude", "id: codex");
    assert_eq!(
        surviving(&pinned(&["build"]), Some(TWO), &inherited).dropped,
        vec![(NodeId::from("build"), PinDropped::InheritedAxesChanged)]
    );

    let gone = TWO.replace(
            "  - id: build\n    kind: agent\n    deps: [design]\n    output: build.md\n    prompt: build it\n",
            "",
        );
    assert_eq!(
        surviving(&pinned(&["build"]), Some(TWO), &gone).dropped,
        vec![(NodeId::from("build"), PinDropped::NodeGone)]
    );
}

/// A pin that still holds is not in the list — the cards read it to decide
/// what to say, and a kept pin saying "unpinned" would be a lie.
#[test]
fn a_pin_that_holds_is_not_reported_as_dropped() {
    let elsewhere = TWO.replace("build it", "build it twice");
    let surviving = surviving(&pinned(&["design", "build"]), Some(TWO), &elsewhere);
    assert_eq!(surviving.kept.to_vec(), vec![NodeId::from("design")]);
    assert_eq!(
        surviving
            .dropped
            .iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        vec![&NodeId::from("build")]
    );
}

#[test]
fn text_that_does_not_parse_clears_every_pin() {
    assert!(
        surviving(&pinned(&["design"]), Some("nodes: ["), TWO)
            .kept
            .is_empty(),
        "the old text could not be compared against"
    );
    assert!(
        surviving(&pinned(&["design"]), Some(TWO), "nodes: [")
            .kept
            .is_empty(),
        "the new text could not be compared against"
    );
    assert!(
        surviving(&pinned(&["design"]), None, TWO).kept.is_empty(),
        "there was no old text at all"
    );
}
