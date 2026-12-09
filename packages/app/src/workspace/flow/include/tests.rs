use super::*;
use crate::workspace::flow::paths::FlowOrigin;

fn write(dir: &std::path::Path, name: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), text).unwrap();
}

/// The narrowest scope with the name wins, as it does in the picker; a
/// lane's repository flows live under its `.daruda/flows`.
#[test]
fn an_include_is_found_where_the_picker_would_find_it() {
    let root = tempfile::tempdir().unwrap();
    let sources = FlowSources {
        lane: root.path().join("lane"),
        project: Some(root.path().join("project")),
        global: root.path().join("global"),
    };
    let repo = crate::workspace::flow::paths::flows_dir(&sources.lane);
    write(&sources.global, "review.yaml", "global");
    write(sources.project.as_ref().unwrap(), "review.yaml", "project");
    write(
        sources.project.as_ref().unwrap(),
        "lint.yml",
        "project lint",
    );
    write(&repo, "review.yaml", "repo");

    let rows: Vec<(&str, Option<(&str, FlowOrigin)>)> = vec![
        ("review", Some(("repo", FlowOrigin::Repo))),
        ("review.yaml", Some(("repo", FlowOrigin::Repo))),
        ("lint", Some(("project lint", FlowOrigin::Project))),
        ("missing", None),
    ];
    for (name, want) in rows {
        let got = sources
            .locate(name)
            .map(|(path, origin)| (std::fs::read_to_string(path).unwrap(), origin));
        assert_eq!(
            got,
            want.map(|(text, origin)| (text.to_string(), origin)),
            "{name}"
        );
    }
    // Two spellings in two scopes: the same file the picker's listing
    // would name, whichever it is.
    write(&repo, "audit.yml", "repo audit");
    write(&sources.global, "audit.yaml", "global audit");
    let listed = sources
        .list_flows()
        .into_iter()
        .find(|found| crate::workspace::flow::paths::names_flow(&found.path, "audit"))
        .map(|found| found.path);
    assert_eq!(sources.locate("audit").map(|(path, _)| path), listed);

    let found = IncludeSource::find(&sources, "lint")
        .expect("read")
        .expect("found");
    assert_eq!(found.text, "project lint");
    assert_eq!(found.dir, sources.project.clone().unwrap());
}

/// A flow found that is not UTF-8 is unreadable, as a run finds it —
/// not missing, and not patched into text nobody wrote — and the card's
/// recording read sees it the same way.
#[test]
fn an_include_that_is_not_text_is_unreadable_not_missing() {
    let root = tempfile::tempdir().unwrap();
    let sources = FlowSources {
        lane: root.path().join("lane"),
        project: None,
        global: root.path().join("global"),
    };
    std::fs::create_dir_all(&sources.global).unwrap();
    std::fs::write(sources.global.join("steps.yaml"), [0xff, 0xfe, b'\n']).unwrap();
    let text = "version: 1\nnodes:\n  - id: s\n    kind: include\n    flow: steps\n";
    let unreadable = |result: Result<LoadedFlow, FlowError>| match result {
        Err(FlowError::Validate(issues)) => issues.iter().any(|issue| {
            matches!(
                &issue.kind,
                daruda_flow::error::ValidationKind::IncludeUnreadable { flow, .. }
                    if flow == "steps"
            )
        }),
        _ => false,
    };
    assert!(
        unreadable(load_flow(text, None, Some(&sources))),
        "the run's read"
    );
    let recording = RecordingSources::new(&sources);
    assert!(
        unreadable(daruda_flow::load_with(text, None, &recording)),
        "the card's read"
    );
    assert!(
        recording.into_seen()[0].file.is_some(),
        "the bytes it read are still what the card saw"
    );
}

#[test]
fn a_flow_with_an_include_loads_only_with_somewhere_to_look() {
    let root = tempfile::tempdir().unwrap();
    let sources = FlowSources {
        lane: root.path().join("lane"),
        project: None,
        global: root.path().join("global"),
    };
    write(
        &sources.global,
        "steps.yaml",
        "version: 1\nnodes:\n  - id: a\n    kind: command\n    run: \"true\"\n",
    );
    let text = "version: 1\nnodes:\n  - id: s\n    kind: include\n    flow: steps\n";
    let loaded = load_flow(text, None, Some(&sources)).expect("the include expands");
    assert_eq!(loaded.flow().nodes[0].id, "s--a");
    assert!(load_flow(text, None, None).is_err());
    assert!(inspect_flow(text, None, Some(&sources)).is_ok());
}
