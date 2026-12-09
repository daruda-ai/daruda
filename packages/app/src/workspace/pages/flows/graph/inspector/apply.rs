//! From the form's values onto the file's shape.
//!
//! Pure, and the only place that knows how a form maps onto a `FlowFile`. The
//! rename sweep and the graph edits (add, remove, link) are the flow crate's
//! (`daruda_flow::authoring`); this maps the form's own values.

use daruda_flow::NodeId;
use daruda_flow::parse::FlowFile;

use super::fields::{
    AttemptsField, FailFields, KindChoice, NodeFields, SourceField, TimeoutField, TurnsField,
};

/// Write `fields` onto the node `node` names, mentions included.
///
/// Pure, and the only place that knows how a form maps onto the file: a rename
/// is this function moving one string and then every reference to it, which the
/// differ turns into the handful of text edits that says.
pub(in crate::workspace) fn node_fields(file: &mut FlowFile, node: &NodeId, fields: &NodeFields) {
    use daruda_flow::parse::{NodeKindFile, PromptSource};

    let Some(index) = file.nodes.iter().position(|n| &n.id == node) else {
        return;
    };
    let target = &mut file.nodes[index];
    // The form's fields describe an agent or a command; written over an
    // include they would replace another flow with one of those.
    if matches!(target.kind, NodeKindFile::Include { .. }) {
        return;
    }
    target.deps = fields
        .deps
        .iter()
        .map(|d| NodeId::from(d.as_str()))
        .collect();
    target.timeout = match &fields.timeout {
        TimeoutField::Set(duration) => Some(*duration),
        // Unreadable text never reaches here — the form refuses to save on it.
        TimeoutField::Absent | TimeoutField::Unreadable(_) => None,
    };

    target.cwd = fields.cwd.as_ref().map(std::path::PathBuf::from);
    // The form compares `run` trimmed, so a block scalar's trailing newline is
    // not a change; keeping the file's text leaves an untouched line alone.
    let run = match &target.kind {
        NodeKindFile::Command { run, .. } if run.trim() == fields.body.run => run.clone(),
        _ => fields.body.run.clone(),
    };
    // The kind is the form's to say: switching it replaces the node's body
    // wholesale, and the boxes for the other kind have been alive all along.
    target.kind = match fields.body.kind {
        KindChoice::Agent => NodeKindFile::Agent {
            agent: fields.agent.to_override(),
            prompt: match &fields.body.prompt {
                SourceField::Inline(text) => PromptSource::Prompt(text.clone()),
                SourceField::File(path) => PromptSource::PromptFile(path.into()),
            },
            output: std::path::PathBuf::from(&fields.body.output),
            output_schema: schema_of(&target.kind),
            continue_until: continue_until_of(&target.kind),
            max_turns: match &fields.max_turns {
                TurnsField::Set(n) => Some(*n),
                // Absent stays absent: a node that never mentioned turns must
                // not grow the key because someone renamed it.
                TurnsField::Absent | TurnsField::Unreadable(_) => None,
            },
            on_fail: retry_of(&target.kind, &fields.body.on_fail),
        },
        KindChoice::Command => NodeKindFile::Command {
            run,
            on_fail: repair_of(&target.kind, &fields.body.on_fail),
        },
    };

    // The rename and every mention of the old name: `deps`, a gate's `rerun`
    // and the output references in each node's text.
    daruda_flow::authoring::rename_node(file, node, &NodeId::from(fields.id.as_str()));
}

/// Apply every draft before sweeping renames, so later drafts cannot restore
/// references to an earlier node's old name. Temporary IDs also support swaps.
pub(in crate::workspace) fn draft_fields(file: &mut FlowFile, drafts: &[(NodeId, NodeFields)]) {
    for (node, fields) in drafts {
        let mut same_id = fields.clone();
        same_id.id = node.to_string();
        node_fields(file, node, &same_id);
    }
    let mut renames = Vec::new();
    for (node, fields) in drafts
        .iter()
        .filter(|(node, fields)| node.as_str() != fields.id)
    {
        let temporary = (0..)
            .map(|n| NodeId::from(format!("draft-rename-{n}")))
            .find(|id| {
                !file.nodes.iter().any(|node| &node.id == id)
                    && !drafts.iter().any(|(_, fields)| fields.id == id.as_str())
            })
            .expect("finite nodes leave a temporary ID available");
        let Some(current) = file.nodes.iter().find(|n| &n.id == node) else {
            continue;
        };
        let Some(mut intermediate) = super::fields::fields_of(current) else {
            continue;
        };
        intermediate.id = temporary.to_string();
        node_fields(file, node, &intermediate);
        renames.push((temporary, fields.id.clone()));
    }
    for (temporary, final_id) in renames {
        if let Some(mut fields) = file
            .nodes
            .iter()
            .find(|n| n.id == temporary)
            .and_then(super::fields::fields_of)
        {
            fields.id = final_id;
            node_fields(file, &temporary, &fields);
        }
    }
}

/// The shape the node already declared for its output, carried across a save.
///
/// **The form has no box for it** — a schema is written in the YAML editor — so
/// rebuilding the node without this deletes it. The differ compares key by key,
/// which turns a dropped field into a deletion edit in the file: every save on
/// every agent node would quietly take the schema with it.
fn schema_of(
    kind: &daruda_flow::parse::NodeKindFile,
) -> Option<Box<daruda_flow::parse::SchemaSubset>> {
    use daruda_flow::parse::NodeKindFile;
    match kind {
        NodeKindFile::Agent { output_schema, .. } => output_schema.clone(),
        NodeKindFile::Command { .. } | NodeKindFile::Include { .. } => None,
    }
}

/// Kept, not rebuilt, for the same reason `schema_of` is: it names a field of
/// the schema and carries a JSON value, so a text box would turn `equals: 1`
/// into `equals: "1"` on the way back. A save that dropped it would take a
/// node's "keep going until it says done" away as a side effect of renaming
/// it.
fn continue_until_of(
    kind: &daruda_flow::parse::NodeKindFile,
) -> Option<Box<daruda_flow::parse::DoneWhenFile>> {
    use daruda_flow::parse::NodeKindFile;
    match kind {
        NodeKindFile::Agent { continue_until, .. } => continue_until.clone(),
        NodeKindFile::Command { .. } | NodeKindFile::Include { .. } => None,
    }
}

/// The retry the form describes, starting from whatever the node held — so a
/// node that was already an agent keeps anything the form does not carry.
fn retry_of(
    current: &daruda_flow::parse::NodeKindFile,
    fields: &FailFields,
) -> daruda_flow::parse::AgentFailFile {
    let mut policy = match current {
        daruda_flow::parse::NodeKindFile::Agent { on_fail, .. } => on_fail.clone(),
        daruda_flow::parse::NodeKindFile::Command { .. }
        | daruda_flow::parse::NodeKindFile::Include { .. } => Default::default(),
    };
    apply_retry(&mut policy, fields);
    policy
}

fn repair_of(
    current: &daruda_flow::parse::NodeKindFile,
    fields: &FailFields,
) -> daruda_flow::parse::GateFailFile {
    let mut policy = match current {
        daruda_flow::parse::NodeKindFile::Command { on_fail, .. } => on_fail.clone(),
        daruda_flow::parse::NodeKindFile::Agent { .. }
        | daruda_flow::parse::NodeKindFile::Include { .. } => Default::default(),
    };
    apply_repair(&mut policy, fields);
    policy
}

/// An agent node's retry. Prose or a file, never both — which is what the engine
/// refuses (`ConflictingField`), and what this shape makes impossible.
fn apply_retry(policy: &mut daruda_flow::parse::AgentFailFile, fields: &FailFields) {
    use daruda_flow::parse::{AgentFailFile, HintSource};
    match fields {
        FailFields::Halt => *policy = AgentFailFile::Halt,
        FailFields::Retry {
            hint,
            max_attempts,
            wait,
        } => {
            *policy = AgentFailFile::Retry {
                hint: match hint {
                    SourceField::Inline(text) => HintSource::Hint(text.clone()),
                    SourceField::File(path) => HintSource::HintFile(path.into()),
                },
                max_attempts: attempts_or_one(max_attempts),
                wait: duration_of(wait),
            };
        }
        // A gate's policy on an agent node cannot happen: the form is built from
        // the node's own kind, and a mismatch means the file moved under it —
        // which the first gate has already refused.
        FailFields::Repair { .. } => {}
    }
}

/// A gate's repair.
fn apply_repair(policy: &mut daruda_flow::parse::GateFailFile, fields: &FailFields) {
    use daruda_flow::parse::GateFailFile;
    match fields {
        FailFields::Halt => *policy = GateFailFile::Halt,
        FailFields::Repair {
            fix,
            rerun,
            max_attempts,
            wait,
        } => {
            *policy = GateFailFile::Repair {
                fix: fix.clone(),
                rerun: rerun.iter().map(|r| NodeId::from(r.as_str())).collect(),
                max_attempts: attempts_or_one(max_attempts),
                wait: duration_of(wait),
            };
        }
        FailFields::Retry { .. } => {}
    }
}

/// The form refuses to save an unreadable count, so the fallback is only for a
/// shape that cannot arrive — one attempt, which is what "no retry" means.
fn attempts_or_one(field: &AttemptsField) -> u32 {
    match field {
        AttemptsField::Set(n) => *n,
        AttemptsField::Unreadable(_) => 1,
    }
}

fn duration_of(field: &TimeoutField) -> Option<std::time::Duration> {
    match field {
        TimeoutField::Set(d) => Some(*d),
        TimeoutField::Absent | TimeoutField::Unreadable(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fields::BodyFields;
    use super::*;
    use daruda_flow::parse::{GateFailFile, NodeKindFile};

    const GATE_FLOW: &str = "\
version: 1
nodes:
  - id: build
    kind: agent
    output: build.md
    prompt: build it
  - id: check
    kind: command
    deps: [build]
    run: cargo test
    on_fail:
      repair:
        fix: fix the tests
        rerun: [build]
        max_attempts: 2
";

    #[test]
    fn batch_renames_keep_references_in_other_drafts_and_support_swaps() {
        let mut file = daruda_flow::parse::parse_flow_file(GATE_FLOW).unwrap();
        let mut build = super::super::fields::fields_of(&file.nodes[0]).unwrap();
        build.id = "check".into();
        let mut check = super::super::fields::fields_of(&file.nodes[1]).unwrap();
        check.id = "build".into();
        check.body.run = "cat {{node.build.output}}".into();
        draft_fields(
            &mut file,
            &[("build".into(), build), ("check".into(), check)],
        );
        assert_eq!(file.nodes[0].id.as_str(), "check");
        assert_eq!(file.nodes[1].id.as_str(), "build");
        assert_eq!(file.nodes[1].deps, [NodeId::from("check")]);
        let NodeKindFile::Command {
            run,
            on_fail: GateFailFile::Repair { rerun, .. },
        } = &file.nodes[1].kind
        else {
            panic!("command repair");
        };
        assert_eq!(run, "cat {{node.check.output}}");
        assert_eq!(rerun, &[NodeId::from("check")]);
    }

    fn fields_renaming(to: &str) -> NodeFields {
        NodeFields {
            id: to.to_string(),
            deps: Vec::new(),
            timeout: TimeoutField::Absent,
            max_turns: TurnsField::Absent,
            cwd: None,
            agent: Default::default(),
            body: BodyFields {
                kind: KindChoice::Agent,
                prompt: SourceField::Inline("build it".into()),
                output: "build.md".into(),
                run: String::new(),
                on_fail: FailFields::Halt,
            },
        }
    }

    const INCLUDE_FLOW: &str = "\
version: 1
nodes:
  - id: build
    kind: agent
    output: build.md
    prompt: build it
  - id: review
    kind: include
    flow: pr-review
    deps: [build]
    inputs:
      notes: \"{{node.build.output}}\"
      focus: security
";

    /// The form has no box for an include's body, so it never builds fields
    /// for one, and a save addressed to one leaves it as it was.
    #[test]
    fn the_form_cannot_rewrite_an_include() {
        let file = daruda_flow::parse::parse_flow_file(INCLUDE_FLOW).expect("fixture parses");
        assert!(super::super::fields::fields_of(&file.nodes[1]).is_none());

        let mut saved = file.clone();
        let build = super::super::fields::fields_of(&file.nodes[0]).unwrap();
        node_fields(&mut saved, &"review".into(), &build);
        assert_eq!(saved, file, "fields aimed at the include change nothing");
    }

    /// A node that is not there is not an error and not a change — the file the
    /// form was built against has moved on, which the first gate has refused.
    #[test]
    fn applying_to_a_node_that_is_gone_changes_nothing() {
        let mut file = daruda_flow::parse::parse_flow_file(GATE_FLOW).expect("fixture parses");
        let before = file.clone();
        node_fields(&mut file, &"nobody".into(), &fields_renaming("x"));
        assert_eq!(file, before);
    }
}
