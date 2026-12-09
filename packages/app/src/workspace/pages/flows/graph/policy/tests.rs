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

fn model(text: &str) -> FlowGraphModel {
    model_from(text, None).expect("the fixture loads")
}

#[test]
fn the_same_bytes_are_nothing_to_do() {
    let current = model(TWO);
    assert_eq!(
        decide(Ok(TWO.to_string()), Some(TWO), Drawn::Graph(&current), None),
        Reload::Unchanged
    );
}

/// A file that includes another reads the same while the other changes
/// under it: the same bytes are read again, and only a different picture
/// redraws.
#[test]
fn the_same_bytes_with_an_edited_include_redraw() {
    let root = tempfile::tempdir().unwrap();
    let sources = crate::workspace::flow::paths::FlowSources {
        lane: root.path().join("lane"),
        project: None,
        global: root.path().join("global"),
    };
    std::fs::create_dir_all(&sources.global).unwrap();
    let steps = |nodes: &str| format!("version: 1\nnodes:\n{nodes}");
    let one = "  - id: a\n    kind: command\n    run: \"true\"\n";
    let two = "  - id: a\n    kind: command\n    run: \"true\"\n  - id: b\n    kind: command\n    deps: [a]\n    run: \"true\"\n";
    std::fs::write(sources.global.join("steps.yaml"), steps(one)).unwrap();
    let text = "version: 1\nnodes:\n  - id: s\n    kind: include\n    flow: steps\n";
    let current = model_from(text, Some(&sources)).expect("the include expands");

    assert_eq!(
        decide(
            Ok(text.to_string()),
            Some(text),
            Drawn::Graph(&current),
            Some(&sources)
        ),
        Reload::Unchanged,
        "nothing changed anywhere"
    );
    std::fs::write(sources.global.join("steps.yaml"), steps(two)).unwrap();
    assert!(
        matches!(
            decide(
                Ok(text.to_string()),
                Some(text),
                Drawn::Graph(&current),
                Some(&sources)
            ),
            Reload::Restamp { .. }
        ),
        "the included flow grew, and the card says so"
    );
}

/// The common save: one field, same nodes. The canvas has to survive it.
#[test]
fn a_changed_field_keeps_the_layout() {
    let current = model(TWO);
    let edited = TWO.replace("build it", "build it twice");
    assert!(matches!(
        decide(Ok(edited), Some(TWO), Drawn::Graph(&current), None),
        Reload::Restamp { .. }
    ));
}

#[test]
fn a_node_arriving_or_leaving_is_a_new_layout() {
    let current = model(TWO);
    let gone = TWO.replace(
            "  - id: build\n    kind: agent\n    deps: [design]\n    output: build.md\n    prompt: build it\n",
            "",
        );
    assert!(matches!(
        decide(Ok(gone), Some(TWO), Drawn::Graph(&current), None),
        Reload::Rebuild { .. }
    ));
}

/// A line changing moves nothing on a card and everything in the layout.
#[test]
fn a_dependency_changing_is_a_new_layout() {
    let current = model(TWO);
    let unchained = TWO.replace("    deps: [design]\n", "");
    assert!(matches!(
        decide(Ok(unchained), Some(TWO), Drawn::Graph(&current), None),
        Reload::Rebuild { .. }
    ));
}

/// The trap a restored file walked into: nothing on screen, and bytes that
/// match what the pane last held. Keeping the text would make this
/// `Unchanged` and leave the pane on its message for good — so a fall to
/// `Unreadable` drops the text with it.
#[test]
fn a_file_that_could_not_be_read_keeps_no_text() {
    let error = FlowGraphError::Parse {
        detail: "gone".into(),
    };
    assert_eq!(
        decide(
            Err(error.clone()),
            Some(TWO),
            Drawn::Graph(&model(TWO)),
            None
        ),
        Reload::Unreadable { text: None, error }
    );
}

/// But a file that reads and does not load keeps its bytes: reading the
/// same broken file again is genuinely nothing to do.
#[test]
fn a_file_that_does_not_load_keeps_its_bytes() {
    let broken = "nodes: [".to_string();
    let Reload::Unreadable { text, .. } = decide(
        Ok(broken.clone()),
        Some(TWO),
        Drawn::Graph(&model(TWO)),
        None,
    ) else {
        panic!("a file that does not load is unreadable");
    };
    assert_eq!(text.as_deref(), Some(broken.as_str()));
}

#[test]
fn the_same_failure_twice_is_nothing_to_do() {
    let error = FlowGraphError::Parse {
        detail: "same".into(),
    };
    assert_eq!(
        decide(Err(error.clone()), None, Drawn::Nothing(&error), None),
        Reload::Unchanged
    );
    let other = FlowGraphError::Parse {
        detail: "different".into(),
    };
    assert!(matches!(
        decide(Err(other), None, Drawn::Nothing(&error), None),
        Reload::Unreadable { .. }
    ));
}
