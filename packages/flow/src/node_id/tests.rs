use super::*;
use std::collections::HashMap;

/// The file format, pinned. Written as a literal rather than a round-trip
/// through the type so that it keeps saying what the bytes are even if the
/// type changes shape again.
#[test]
fn an_id_is_the_bare_string_it_was() {
    assert_eq!(
        serde_json::to_string(&NodeId::from("design")).unwrap(),
        "\"design\""
    );
    assert_eq!(
        serde_json::from_str::<NodeId>("\"design\"").unwrap(),
        NodeId::from("design")
    );
}

/// The other format an id is written in, and the one a person reads:
/// `run.yaml` is the run's own spec, and a node named `{0: design}` there
/// would be unreadable long before it stopped loading. Asserted directly
/// rather than left to `resolve`'s round-trip, which would also pass on a
/// shape that was wrong symmetrically.
#[test]
fn an_id_is_a_bare_scalar_in_yaml_too() {
    assert_eq!(
        yaml_serde::to_string(&NodeId::from("design"))
            .unwrap()
            .trim(),
        "design"
    );
    assert_eq!(
        yaml_serde::from_str::<NodeId>("design").unwrap(),
        NodeId::from("design")
    );
}

/// A record or journal line holds ids inside a list, which is where a
/// non-transparent wrapper would show up as `[{"0":"design"}]`.
#[test]
fn a_list_of_ids_is_a_list_of_strings() {
    let ids = vec![NodeId::from("design"), NodeId::from("build")];
    assert_eq!(
        serde_json::to_string(&ids).unwrap(),
        "[\"design\",\"build\"]"
    );
}

#[test]
fn a_map_of_ids_answers_a_str() {
    let m = HashMap::from([(NodeId::from("design"), 1)]);
    assert_eq!(m.get("design"), Some(&1));
    assert_eq!(m.get("build"), None);
}

#[test]
fn an_id_says_itself() {
    let id = NodeId::from("design");
    assert_eq!(id.to_string(), "design");
    assert_eq!(id.as_str(), "design");
    assert!(id == "design", "an assertion can name the id it expects");
    assert!(id != "build");
}
