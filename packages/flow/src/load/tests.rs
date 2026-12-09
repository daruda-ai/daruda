use super::*;
use crate::error::ValidationKind;

#[test]
fn a_valid_flow_yields_both_the_model_and_its_graph() {
    let loaded = load(
        "\
version: 1
nodes:
  - id: a
    kind: command
    run: \"true\"
  - id: b
    kind: command
    deps: [a]
    run: \"true\"
",
        None,
    )
    .expect("valid flow loads");
    assert_eq!(loaded.flow().nodes.len(), 2);
    assert_eq!(loaded.graph().topological_order(), vec!["a", "b"]);
}

#[test]
fn a_parse_error_stays_a_parse_error() {
    assert!(matches!(load("nodes: []", None), Err(FlowError::Parse(_))));
}

/// A cycle is a graph fact, but the host sees one error type. Without
/// this bridge `GraphError` would have no route out of the crate.
#[test]
fn a_cycle_reaches_the_caller_as_a_validation_issue() {
    let err = load(
        "\
version: 1
nodes:
  - id: a
    kind: command
    deps: [b]
    run: \"true\"
  - id: b
    kind: command
    deps: [a]
    run: \"true\"
",
        None,
    )
    .expect_err("cyclic");
    match err {
        FlowError::Validate(issues) => {
            assert!(
                issues
                    .iter()
                    .any(|i| matches!(i.kind, ValidationKind::Cycle))
            );
        }
        other => panic!("expected a validation error, got {other:?}"),
    }
}

#[test]
fn an_unknown_dep_reaches_the_caller_named() {
    let err = load(
        "version: 1\nnodes:\n  - id: a\n    kind: command\n    deps: [ghost]\n    run: \"true\"\n",
        None,
    )
    .expect_err("unknown dep");
    match err {
        FlowError::Validate(issues) => {
            assert!(
                issues.iter().any(
                    |i| matches!(&i.kind, ValidationKind::UnknownDep { dep } if dep == "ghost")
                )
            )
        }
        other => panic!("expected a validation error, got {other:?}"),
    }
}

#[test]
fn merge_issues_reach_the_caller_too() {
    let err = load(
        "version: 1\nnodes:\n  - id: a\n    kind: agent\n    output: a.md\n    prompt: write\n",
        None,
    )
    .expect_err("no agent named anywhere");
    match err {
        FlowError::Validate(issues) => {
            assert!(
                issues
                    .iter()
                    .any(|i| matches!(i.kind, ValidationKind::MissingAgent))
            );
        }
        other => panic!("expected a validation error, got {other:?}"),
    }
}

/// The split the editor needs: a rule the last stage refuses is about a
/// flow that resolved and whose graph built, so both are there to draw —
/// while `load`, which every path to a paid session goes through, still
/// refuses it.
#[test]
fn a_graph_rule_refuses_a_run_and_still_yields_a_flow_to_draw() {
    // Two nodes writing one file: caught by `validate`, which needs the
    // resolved flow it is about.
    const CLASHING: &str = "\
version: 1
defaults: { agent: { id: claude } }
nodes:
  - id: a
    kind: agent
    output: shared.md
    prompt: write
  - id: b
    kind: agent
    deps: [a]
    output: shared.md
    prompt: write
";
    let inspected = inspect(CLASHING, None).expect("it resolves and its graph builds");
    assert_eq!(
        inspected.loaded.flow().nodes.len(),
        2,
        "both cards are there"
    );
    assert!(
        inspected
            .issues
            .iter()
            .any(|i| matches!(i.kind, ValidationKind::DuplicateOutput)),
        "{:?}",
        inspected.issues
    );
    assert!(
        matches!(load(CLASHING, None), Err(FlowError::Validate(_))),
        "and it is still not runnable"
    );
}

/// The earlier stages have nothing to offer an editor: a cycle leaves no
/// graph, so `inspect` fails the same way `load` does rather than handing
/// back half a picture.
#[test]
fn a_stage_before_the_last_one_leaves_nothing_to_draw() {
    const CYCLIC: &str = "\
version: 1
nodes:
  - id: a
    kind: command
    deps: [b]
    run: \"true\"
  - id: b
    kind: command
    deps: [a]
    run: \"true\"
";
    assert!(matches!(inspect(CYCLIC, None), Err(FlowError::Validate(_))));
    assert!(
        inspect("nodes: [", None).is_err(),
        "and neither does a parse error"
    );
}
