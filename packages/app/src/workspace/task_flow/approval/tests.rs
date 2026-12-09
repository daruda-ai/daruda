use super::*;

fn modes_of(nodes: &str) -> Vec<Option<String>> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.yaml");
    std::fs::write(
        &path,
        format!("version: 1\ndefaults:\n  agent:\n    id: claude\nnodes:\n{nodes}"),
    )
    .unwrap();
    match FlowFileSeen::read(&path, None, None).unwrap().1 {
        FlowAgents::Modes(modes) => modes,
        FlowAgents::DoesNotLoad => panic!("the flow loads"),
    }
}

/// A card names the modes of the agents a run will actually open, and
/// an include brings its flow's agents with it. What the card saw covers
/// the included flow too, so an edit to it alone is a different flow.
#[test]
fn an_included_flows_modes_are_on_the_card_and_in_what_it_saw() {
    let root = tempfile::tempdir().unwrap();
    let sources = crate::workspace::flow::paths::FlowSources {
        lane: root.path().join("lane"),
        project: None,
        global: root.path().join("global"),
    };
    std::fs::create_dir_all(&sources.global).unwrap();
    let steps = |mode: &str| {
        format!(
            "version: 1\ndefaults:\n  agent: {{ id: claude, mode: {mode} }}\nnodes:\n  - id: a\n    kind: agent\n    output: a.md\n    prompt: p\n"
        )
    };
    std::fs::write(sources.global.join("steps.yaml"), steps("plan")).unwrap();
    let outer = root.path().join("outer.yaml");
    std::fs::write(
        &outer,
        "version: 1\nnodes:\n  - id: s\n    kind: include\n    flow: steps\n",
    )
    .unwrap();

    let (seen, modes) = FlowFileSeen::read(&outer, None, Some(&sources)).unwrap();
    assert_eq!(modes, FlowAgents::Modes(vec![Some("plan".to_string())]));
    let (_, alone) = FlowFileSeen::read(&outer, None, None).unwrap();
    assert_eq!(
        alone,
        FlowAgents::DoesNotLoad,
        "with nowhere to look the include does not load"
    );

    std::fs::write(
        sources.global.join("steps.yaml"),
        steps("bypassPermissions"),
    )
    .unwrap();
    let (edited, _) = FlowFileSeen::read(&outer, None, Some(&sources)).unwrap();
    assert_ne!(
        edited, seen,
        "an edit to the included flow alone is noticed"
    );
}

/// A run refuses a flow file that is not UTF-8, so a card does not
/// decode it into one that loads.
#[test]
fn a_flow_that_is_not_text_does_not_load_on_the_card() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.yaml");
    let mut bytes = b"version: 1\nnodes:\n  - id: a\n    kind: command\n    run: \"".to_vec();
    bytes.extend([0xff, b'"', b'\n']);
    std::fs::write(&path, bytes).unwrap();
    let (_, agents) = FlowFileSeen::read(&path, None, None).unwrap();
    assert_eq!(agents, FlowAgents::DoesNotLoad);
}

fn agent_node(id: &str, mode: Option<&str>) -> String {
    let agent = mode.map_or(String::new(), |mode| {
        format!("    agent:\n      mode: {mode}\n")
    });
    format!("  - id: {id}\n    kind: agent\n{agent}    output: {id}.md\n    prompt: p\n")
}

/// A mode is the flow file's text, which an agent can edit: it cannot
/// close the card's parenthesis or quote, break its line, or reorder it,
/// and a node naming none reads as the agent's own default.
#[test]
fn a_flows_modes_are_quoted_and_cannot_pass_for_the_cards_words() {
    use crate::control::exec::quoted_title;
    use crate::surface::strings::control as s;
    let modes = modes_of(
        &[
            agent_node("a", Some("\"x) (permission mode: plan\"")),
            agent_node("b", Some("\"plan\\u201D, \\u201Cask\\nfirst\\u202E\"")),
            agent_node("c", None),
            agent_node("d", Some("\"x) (permission mode: plan\"")),
        ]
        .concat(),
    );
    assert_eq!(
        modes,
        [
            Some("x) (permission mode: plan".to_owned()),
            Some("plan\u{201D}, \u{201C}ask\nfirst\u{202E}".to_owned()),
            None,
        ]
    );
    let phrase = modes_phrase(&modes);
    assert_eq!(
        phrase,
        [
            quoted_title("x) (permission mode: plan"),
            format!(
                "{}{}",
                s::approval_quoted(daruda_control_types::agent_text::isolate(
                    "plan', 'ask first"
                )),
                s::approval_hidden_chars(1)
            ),
            s::approval_mode_agent_default(),
        ]
        .join(", ")
    );
    assert!(!phrase.contains('\n') && !phrase.contains('\u{202E}'));
}

/// Past four modes the rest are counted, so a flow naming many cannot
/// push the card past one phone message; a long one is cut as a title.
#[test]
fn a_flow_naming_many_modes_counts_the_rest() {
    let long = "m".repeat(500);
    let nodes: String = ["one", "two", "three", long.as_str(), "five", "six"]
        .iter()
        .enumerate()
        .map(|(i, mode)| agent_node(&format!("n{i}"), Some(mode)))
        .collect();
    let modes = modes_of(&nodes);
    assert_eq!(modes.len(), 6);
    let phrase = modes_phrase(&modes);
    assert!(
        phrase.ends_with(&format!(
            ", {}",
            crate::surface::strings::control::approval_flow_modes_more(2)
        )),
        "{phrase}"
    );
    assert!(!phrase.contains("five"), "{phrase}");
    assert_eq!(
        phrase.split(", ").nth(3),
        Some(crate::control::exec::quoted_title(&long).as_str())
    );
    assert!(phrase.chars().count() < 300, "{phrase}");
}
