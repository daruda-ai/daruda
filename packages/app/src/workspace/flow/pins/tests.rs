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

/// A lane that has never run this flow has nothing to reuse, and says so
/// rather than pointing the engine at a path it invented.
#[test]
fn no_previous_run_leaves_every_pin_unavailable() {
    let resolved = resolve_in(&["design".into()], TWO, None, None, None);
    assert!(resolved.reuse.is_empty());
    assert_eq!(resolved.unavailable, vec![NodeId::from("design")]);
}
