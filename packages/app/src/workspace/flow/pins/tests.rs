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
  - id: gate
    kind: command
    run: \"true\"
";

/// A run directory as the engine leaves one: the spec it ran, a journal
/// saying what passed, and the outputs. Written as the engine writes them,
/// because reading those back is exactly what is under test.
fn run_dir(spec: &str, passed: &[&str], files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(RUN_SPEC), spec).expect("the run's spec");
    let mut journal = "{\"kind\":\"started\",\"v\":1,\"profile\":null}\n".to_string();
    for node in passed {
        journal.push_str(&format!(
            "{{\"kind\":\"attempt\",\"v\":1,\"node\":\"{node}\",\"attempt\":1,\
                 \"evidence_seq\":1,\"outcome\":{{\"result\":\"passed\"}},\
                 \"spent\":{{\"node_runs\":1}}}}\n"
        ));
    }
    std::fs::write(dir.path().join(daruda_flow::journal::JOURNAL_FILE), journal).expect("journal");
    for file in files {
        std::fs::write(dir.path().join(file), "done\n").expect("output");
    }
    dir
}

#[test]
fn a_node_that_passed_resolves_to_that_runs_output() {
    let dir = run_dir(TWO, &["design"], &["design.md"]);
    let resolved = resolve_in(&["design".into()], TWO, None, None, Some(dir.path()));
    assert_eq!(
        resolved.reuse,
        vec![PinnedOutput {
            node: "design".into(),
            from: dir.path().join("design.md"),
        }]
    );
    assert!(resolved.unavailable.is_empty());
}

/// A run that keeps a run log rather than a journal, as this build
/// writes: its passes resolve the same way.
#[test]
fn a_pass_recorded_in_a_run_log_resolves_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(RUN_SPEC), TWO).expect("the run's spec");
    let log_dir = daruda_flow::run_log::log_dir(dir.path());
    std::fs::create_dir_all(&log_dir).expect("mkdir");
    let event = |seq: u32, body: &str| {
        format!("{{\"v\":1,\"seq\":{seq},\"at_ms\":0,\"kind\":\"event\",\"event\":{body}}}\n")
    };
    let mut log =
        "{\"v\":1,\"seq\":1,\"at_ms\":0,\"kind\":\"opened\",\"epoch\":1,\"build\":\"t\"}\n"
            .to_string();
    log.push_str(&event(
        2,
        "{\"type\":\"run_started\",\"nodes\":[{\"id\":\"design\",\"produces\":\"file\"},\
             {\"id\":\"gate\",\"produces\":\"nothing\"}]}",
    ));
    log.push_str(&event(
        3,
        "{\"type\":\"attempt_started\",\"node\":\"design\",\"generation\":0,\
             \"attempt\":1,\"evidence\":1}",
    ));
    log.push_str(&event(
        4,
        "{\"type\":\"attempt_passed\",\"node\":\"design\",\"record\":{\"attempt\":1,\
             \"evidence\":1,\"turns\":1,\"spent\":{\"node_runs\":1}}}",
    ));
    std::fs::write(daruda_flow::run_log::log_file(dir.path()), log).expect("log");
    std::fs::write(dir.path().join("design.md"), "done\n").expect("output");

    let resolved = resolve_in(&["design".into()], TWO, None, None, Some(dir.path()));

    assert_eq!(
        resolved.reuse,
        vec![PinnedOutput {
            node: "design".into(),
            from: dir.path().join("design.md"),
        }]
    );
}

/// The defect this rule exists for: two flows in one lane can both declare
/// `design -> design.md`, and the newest run in the lane need not be a run
/// of *this* flow. Matching on the id and the path alone copied an
/// unrelated output in and skipped the node with nothing said.
#[test]
fn a_run_of_another_flow_satisfies_nothing() {
    const OTHER: &str = "\
version: 1
defaults:
  agent:
    id: claude
    mode: bypassPermissions
nodes:
  - id: design
    kind: agent
    output: design.md
    prompt: a different job entirely
";
    let dir = run_dir(OTHER, &["design"], &["design.md"]);
    let resolved = resolve_in(&["design".into()], TWO, None, None, Some(dir.path()));
    assert!(resolved.reuse.is_empty(), "{:?}", resolved.reuse);
    assert_eq!(resolved.unavailable, vec![NodeId::from("design")]);
}

/// A run directory with no spec cannot say which flow it was, so it
/// satisfies nothing either — the same answer as disagreeing.
#[test]
fn a_run_with_no_spec_satisfies_nothing() {
    let dir = run_dir(TWO, &["design"], &["design.md"]);
    std::fs::remove_file(dir.path().join(RUN_SPEC)).expect("drop the spec");
    let resolved = resolve_in(&["design".into()], TWO, None, None, Some(dir.path()));
    assert!(resolved.reuse.is_empty(), "{:?}", resolved.reuse);
}

/// Sending a pin the engine cannot satisfy refuses the whole run, so a
/// node the newest run never finished must not be sent at all.
#[test]
fn a_node_that_did_not_pass_is_not_sent() {
    let dir = run_dir(TWO, &[], &["design.md"]);
    let resolved = resolve_in(&["design".into()], TWO, None, None, Some(dir.path()));
    assert!(resolved.reuse.is_empty(), "{:?}", resolved.reuse);
    assert_eq!(resolved.unavailable, vec![NodeId::from("design")]);
}

/// A pin with no file to copy in can only ever be reported back.
#[test]
fn a_pin_with_no_output_file_is_unavailable() {
    for node in [
        // Passed and yet the file is gone — a swept or hand-deleted run
        // directory. The journal alone is not enough to promise a copy.
        "design", // A gate declares no output, so there is no file at all.
        "gate",
    ] {
        let dir = run_dir(TWO, &[node], &[]);
        let resolved = resolve_in(&[node.into()], TWO, None, None, Some(dir.path()));
        assert!(resolved.reuse.is_empty(), "{node}");
        assert_eq!(resolved.unavailable, vec![NodeId::from(node)]);
    }
}

/// A lane that has never run this flow has nothing to reuse, and says so
/// rather than pointing the engine at a path it invented.
#[test]
fn no_previous_run_leaves_every_pin_unavailable() {
    let resolved = resolve_in(&["design".into()], TWO, None, None, None);
    assert!(resolved.reuse.is_empty());
    assert_eq!(resolved.unavailable, vec![NodeId::from("design")]);
}
