use super::*;
use crate::runs::{NodeRunStates, apply_run_event};
use daruda_flow::event::FlowEvent;

/// Every fixture shares one `defaults` block; the test supplies only
/// the nodes. A backslash line-continuation would eat the leading
/// indentation and hand YAML a different document, so the node text is
/// always a plain literal.
const AGENT_DEFAULTS: &str = concat!(
    "version: 1\n",
    "defaults:\n",
    "  agent:\n",
    "    id: claude\n",
    "    mode: bypassPermissions\n",
    "nodes:\n",
);

fn model(nodes: &str) -> FlowGraphModel {
    let yaml = format!("{AGENT_DEFAULTS}{nodes}");
    let loaded = daruda_flow::load(&yaml, None)
        .unwrap_or_else(|e| panic!("fixture should load: {e}\n{yaml}"));
    FlowGraphModel::from_flow(loaded.flow(), Vec::new())
}

fn edge(from: &str, to: &str) -> GraphEdge {
    GraphEdge {
        from: from.into(),
        to: to.into(),
    }
}

#[test]
fn a_chain_becomes_one_edge_per_link() {
    let m = model(
        "  - id: a
    kind: agent
    output: a.md
    prompt: first
  - id: b
    kind: agent
    deps: [a]
    output: b.md
    prompt: second
  - id: c
    kind: agent
    deps: [b]
    output: c.md
    prompt: third
",
    );

    assert_eq!(m.nodes.len(), 3);
    assert_eq!(m.deps, vec![edge("a", "b"), edge("b", "c")]);
    assert!(m.rerun.is_empty());
}

#[test]
fn two_nodes_on_one_parent_both_get_an_edge() {
    let m = model(
        "  - id: root
    kind: agent
    output: root.md
    prompt: go
  - id: left
    kind: agent
    deps: [root]
    output: left.md
    prompt: go
  - id: right
    kind: agent
    deps: [root]
    output: right.md
    prompt: go
",
    );

    let from_root: Vec<_> = m.deps.iter().filter(|e| e.from == "root").collect();
    assert_eq!(from_root.len(), 2, "a fan-out draws both branches");
}

/// The design's two axes meet here: a gate that repairs sends named
/// nodes back, and that line is not a dependency.
#[test]
fn a_gate_s_rerun_becomes_a_back_edge_not_a_dep() {
    let m = model(
        "  - id: review
    kind: agent
    output: review.md
    prompt: review it
  - id: gate
    kind: command
    deps: [review]
    run: \"true\"
    on_fail:
      repair:
        fix: \"{{failure}} {{attempts}} fix it\"
        rerun: [review]
        max_attempts: 2
",
    );

    assert_eq!(
        m.deps,
        vec![edge("review", "gate")],
        "the only dependency is review -> gate"
    );
    assert_eq!(
        m.rerun,
        vec![edge("gate", "review")],
        "and the back edge runs the other way, from the gate"
    );
}

/// An empty `rerun` re-runs the gate alone. There is no edge to draw,
/// so the card is the only place that can say a repair policy exists.
#[test]
fn an_empty_rerun_draws_no_edge_but_still_reports_the_policy() {
    let m = model(
        "  - id: gate
    kind: command
    run: \"true\"
    on_fail:
      repair:
        fix: \"{{failure}} {{attempts}} fix it\"
        max_attempts: 3
",
    );

    assert!(m.rerun.is_empty());
    assert_eq!(
        m.nodes[0].fail,
        FailPolicy::Repair {
            max_attempts: 3,
            rerun_count: 0
        }
    );
}

#[test]
fn an_agent_node_and_a_gate_carry_different_shapes() {
    let m = model(
        "  - id: work
    kind: agent
    agent: { effort: high }
    output: out.md
    timeout: 5m
    prompt: |
      first line worth showing
      second line that is not
  - id: check
    kind: command
    deps: [work]
    run: cargo test
",
    );

    let work = &m.nodes[0];
    assert_eq!(work.fail, FailPolicy::Halt);
    let GraphNodeKind::Agent {
        agent,
        prompt,
        output,
        timeout,
    } = &work.kind
    else {
        panic!("work is an agent node");
    };
    assert_eq!(*timeout, Duration::from_secs(300));
    assert_eq!(agent.id, "claude");
    assert_eq!(agent.effort.as_deref(), Some("high"));
    assert_eq!(
        *prompt,
        PromptSummary::Inline("first line worth showing".into()),
        "the card has one line to spend"
    );
    assert_eq!(output, &PathBuf::from("out.md"));

    assert_eq!(
        m.nodes[1].kind,
        GraphNodeKind::Gate {
            run: "cargo test".into(),
            timeout: Duration::from_secs(600),
        },
        "a gate with no timeout of its own takes the engine's default"
    );
}

#[test]
fn a_file_backed_prompt_keeps_its_path() {
    let m = model(
        "  - id: work
    kind: agent
    output: out.md
    prompt_file: ./prompts/work.md
",
    );

    let GraphNodeKind::Agent { prompt, .. } = &m.nodes[0].kind else {
        panic!("work is an agent node");
    };
    assert_eq!(
        *prompt,
        PromptSummary::File(PathBuf::from("./prompts/work.md"))
    );
}

struct Steps;

impl daruda_flow::IncludeSource for Steps {
    fn find(&self, flow: &str) -> std::io::Result<Option<daruda_flow::IncludedFlow>> {
        Ok((flow == "steps").then(|| daruda_flow::IncludedFlow {
                text: "version: 1\nnodes:\n  - id: a\n    kind: command\n    run: \"true\"\n  - id: b\n    kind: command\n    deps: [a]\n    run: \"true\"\n  - id: c\n    kind: command\n    deps: [a]\n    run: \"true\"\n".to_string(),
                dir: PathBuf::from("/flows"),
            }))
    }
}

const INCLUDING: &str = "\
version: 1
nodes:
  - id: build
    kind: command
    run: \"true\"
  - id: steps
    kind: include
    flow: steps
    profile: quick
    deps: [build]
  - id: ship
    kind: command
    deps: [steps]
    run: \"true\"
";

/// The editor draws the file as written: the include is one card where
/// it stood, with the lines the file drew to and from it.
#[test]
fn an_include_is_drawn_as_one_card() {
    let text = INCLUDING.replace("    profile: quick\n", "");
    let loaded = daruda_flow::load_with(&text, None, &Steps).expect("the include expands");
    let m = FlowGraphModel::collapsed(&loaded, Vec::new());

    let ids: Vec<_> = m.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["build", "steps", "ship"]);
    assert_eq!(
        m.nodes[1].kind,
        GraphNodeKind::Include {
            flow: "steps".into(),
            profile: None,
            members: vec!["steps--a".into(), "steps--b".into(), "steps--c".into()],
        }
    );
    let run: Vec<_> = m.run_ids.iter().map(NodeId::as_str).collect();
    assert_eq!(
        run,
        ["build", "steps--a", "steps--b", "steps--c", "ship"],
        "a run still reports on every member"
    );
    assert_eq!(
        m.deps,
        vec![edge("build", "steps"), edge("steps", "ship")],
        "one line per pair, none inside the include"
    );
    assert!(m.is_include(&"steps".into()));
    assert!(!m.is_include(&"build".into()));

    let expanded = FlowGraphModel::from_flow(loaded.flow(), Vec::new());
    assert_eq!(expanded.nodes.len(), 5, "a run's graph keeps every member");
}

#[test]
fn an_issue_about_a_member_is_the_includes() {
    let text = INCLUDING.replace("    profile: quick\n", "");
    let loaded = daruda_flow::load_with(&text, None, &Steps).expect("the include expands");
    let issue = |node: &str| daruda_flow::error::ValidationIssue {
        node: Some(node.into()),
        kind: daruda_flow::error::ValidationKind::DuplicateOutput,
        message: String::new(),
    };
    let m = FlowGraphModel::collapsed(&loaded, vec![issue("steps--b"), issue("ship")]);
    assert_eq!(m.issues_naming(&"steps".into()), 1);
    assert_eq!(m.issues_naming(&"ship".into()), 1);
}

fn fold(events: &[FlowEvent]) -> NodeRunStates {
    let mut states = NodeRunStates::new();
    for event in events {
        apply_run_event(&mut states, event);
    }
    states
}

fn started(node: &str, attempt: u32) -> FlowEvent {
    FlowEvent::NodeStarted {
        node: node.into(),
        attempt,
    }
}

fn passed(node: &str) -> FlowEvent {
    FlowEvent::NodePassed {
        node: node.into(),
        attempt: 1,
    }
}

fn failed(node: &str) -> FlowEvent {
    FlowEvent::NodeFailed {
        node: node.into(),
        attempt: 1,
        failure: daruda_flow::runner::NodeFailure::ContextExhausted,
    }
}

/// A node nobody has mentioned is pending, not missing.
#[test]
fn a_node_the_run_has_not_reached_is_pending() {
    let states = fold(&[started("design", 1)]);
    assert_eq!(
        states.get("design"),
        Some(&NodeRunState::Running { attempt: 1 })
    );
    assert_eq!(
        states.get("build").copied().unwrap_or_default(),
        NodeRunState::Pending
    );
}

/// The straight line through a run: start, pass, next.
#[test]
fn a_node_that_runs_and_passes_ends_passed() {
    let states = fold(&[started("design", 1), passed("design"), started("build", 1)]);
    assert_eq!(states.get("design"), Some(&NodeRunState::Passed));
    assert_eq!(
        states.get("build"),
        Some(&NodeRunState::Running { attempt: 1 })
    );
}

/// A second attempt is visible as one — the card says which try it is.
#[test]
fn a_retry_reports_its_attempt_number() {
    let states = fold(&[started("design", 1), failed("design"), started("design", 2)]);
    assert_eq!(
        states.get("design"),
        Some(&NodeRunState::Running { attempt: 2 })
    );
}

/// A gate under repair reads as fixing, and goes back to failed when the
/// fix ends — it has not re-run yet, so it is not a pass.
#[test]
fn a_gate_under_repair_is_fixing_then_failed_again() {
    let mid = fold(&[
        failed("gate"),
        FlowEvent::FixStarted {
            gate: "gate".into(),
        },
    ]);
    assert_eq!(mid.get("gate"), Some(&NodeRunState::Fixing));

    let after = fold(&[
        failed("gate"),
        FlowEvent::FixStarted {
            gate: "gate".into(),
        },
        FlowEvent::FixEnded {
            gate: "gate".into(),
            failure: None,
        },
    ]);
    assert_eq!(after.get("gate"), Some(&NodeRunState::Failed));
}

/// The transition `event.rs` says a host cannot infer: a repair sends
/// nodes that already passed back to pending. Miss it and the re-run set
/// keeps the green of a result that no longer holds.
#[test]
fn rerunning_sends_its_members_back_to_pending() {
    let states = fold(&[
        started("design", 1),
        passed("design"),
        started("verdict", 1),
        passed("verdict"),
        failed("gate"),
        FlowEvent::Rerunning {
            gate: "gate".into(),
            members: vec!["verdict".into()],
        },
    ]);
    assert_eq!(
        states.get("verdict"),
        Some(&NodeRunState::Pending),
        "a re-derived node must lose its pass"
    );
    assert_eq!(
        states.get("design"),
        Some(&NodeRunState::Passed),
        "a node outside the rerun set keeps its result"
    );
    assert_eq!(states.get("gate"), Some(&NodeRunState::Failed));
}

/// The end of a run does not repaint anything: the last word on each node
/// is the word that stands.
#[test]
fn the_end_of_a_run_settles_rather_than_clears() {
    let states = fold(&[
        started("design", 1),
        passed("design"),
        FlowEvent::RunEnded {
            end: daruda_flow::event::RunEnd::Done,
        },
    ]);
    assert_eq!(states.get("design"), Some(&NodeRunState::Passed));
}

fn colouring(of_nodes: &[&str]) -> RunColouring {
    RunColouring {
        states: NodeRunStates::new(),
        of_nodes: of_nodes
            .iter()
            .map(|s| daruda_flow::NodeId::from(*s))
            .collect(),
        ended: false,
    }
}

/// A run of a flow with an include reports on the members; the editor
/// draws the include. The picture is still the one the run is about.
#[test]
fn a_run_of_an_include_colours_the_collapsed_picture() {
    let text = INCLUDING.replace("    profile: quick\n", "");
    let loaded = daruda_flow::load_with(&text, None, &Steps).expect("the include expands");
    let m = FlowGraphModel::collapsed(&loaded, Vec::new());
    let ran = colouring(&["build", "steps--a", "steps--b", "steps--c", "ship"]);
    assert!(
        ran.is_about(m.run_ids.iter().cloned()),
        "a run reports on the members the card stands for"
    );
    let before = colouring(&["build", "steps--a", "ship"]);
    assert!(
        !before.is_about(m.run_ids.iter().cloned()),
        "a run of the included flow as it was is a different flow"
    );
}

/// A colouring is about the nodes the run was submitted with — the same ids
/// in the same order. Anything else is a different flow wearing the same
/// names, which is exactly the case that painted a green card on a node
/// that never ran.
#[test]
fn a_colouring_knows_which_nodes_it_is_about() {
    let c = colouring(&["design", "build"]);
    assert!(c.is_about(["design", "build"].iter().map(|s| NodeId::from(*s))));
    assert!(
        !c.is_about(["design"].iter().map(|s| NodeId::from(*s))),
        "a node gone is a different flow"
    );
    assert!(
        !c.is_about(["design", "build", "ship"].iter().map(|s| NodeId::from(*s))),
        "and so is a node arrived"
    );
    assert!(
        !c.is_about(["build", "design"].iter().map(|s| NodeId::from(*s))),
        "order is part of it — the layout is derived from it"
    );
}
