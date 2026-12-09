//! Tests for the public `daruda_agent::skills::import` API.

use daruda_agent::skills::import::*;

#[test]
fn quick_entry_keeps_names_unknown_fields_and_exact_markdown() {
    let source = "---\nname: call-me\nhooks:\n  x: yes\n---\n\n# Do this\n\n";
    let imported = parse(source).unwrap();
    assert_eq!(imported.frontmatter.name.as_deref(), Some("call-me"));
    assert!(imported.frontmatter.extra.contains_key("hooks"));
    assert_eq!(imported.body, "\n# Do this\n\n");
    assert_eq!(imported.source, source);
    assert_eq!(
        parse("# Just instructions\n").unwrap().body,
        "# Just instructions\n"
    );
}

#[test]
fn quick_entry_rejects_unclosed_nonmapping_or_wrongly_typed_frontmatter() {
    for source in [
        "---\nname: x",
        "---\n- item\n---\nbody",
        "---\nname: [wrong]\n---\n",
        "---\nuser-invocable: maybe\n---\n",
    ] {
        assert_eq!(parse(source).err(), Some(InvalidSkill), "{source}");
    }
}
