//! Graph edits on a flow file as written: adding, removing, renaming and
//! linking nodes in a [`FlowFile`].
//!
//! Pure mutations of the pre-resolve wire types. Turning one into text edits
//! that keep the file's comments is `daruda_flow_edit`'s business, and whether
//! the result still runs is `load`'s.

use std::collections::BTreeSet;

use crate::NodeId;
use crate::parse::{
    AgentFailFile, FlowFile, GateFailFile, HintSource, NodeFile, NodeKindFile, PromptSource,
};

/// A node the file does not have yet, chained after `after` when there is one.
///
/// Named `node-N` for the first `N` the file has no node for. An agent with an
/// empty prompt and an output named after it: the shape that loads, so an
/// editor can draw the new node at once and the person types into it.
pub fn new_node(file: &mut FlowFile, after: Option<&NodeId>) -> NodeId {
    let id = next_node_id(file);
    file.nodes.push(NodeFile {
        id: id.clone(),
        deps: after.map(|dep| vec![dep.clone()]).unwrap_or_default(),
        timeout: None,
        cwd: None,
        kind: NodeKindFile::Agent {
            // A fresh node keeps the rule that held before these existed: one
            // prompt, one correction, finished when the output is well-formed.
            continue_until: None,
            max_turns: None,
            agent: None,
            prompt: PromptSource::Prompt(String::new()),
            output: std::path::PathBuf::from(format!("{id}.md")),
            output_schema: None,
            on_fail: Default::default(),
        },
    });
    id
}

/// `node-1`, `node-2`, … — the first the file has no node for. Numbering from the
/// count would collide the moment a node is deleted.
fn next_node_id(file: &FlowFile) -> NodeId {
    (1..)
        .map(|n| NodeId::from(format!("node-{n}")))
        .find(|candidate| !file.nodes.iter().any(|node| &node.id == candidate))
        .unwrap_or_else(|| NodeId::from("node"))
}

/// Rename the node `from` to `to`, and every mention of it with it: `deps`, a
/// gate's `rerun`, and `{{node.<from>.output}}` in every node's own text.
///
/// A name written in several places has to move in all of them, or the flow
/// stops loading. A node the file does not have changes nothing.
pub fn rename_node(file: &mut FlowFile, from: &NodeId, to: &NodeId) {
    if from == to {
        return;
    }
    let Some(node) = file.nodes.iter_mut().find(|n| &n.id == from) else {
        return;
    };
    node.id = to.clone();
    for other in file.nodes.iter_mut() {
        for dep in other.deps.iter_mut() {
            if dep == from {
                *dep = to.clone();
            }
        }
        if let NodeKindFile::Command {
            on_fail: GateFailFile::Repair { rerun, .. },
            ..
        } = &mut other.kind
        {
            for name in rerun.iter_mut() {
                if name == from {
                    *name = to.clone();
                }
            }
        }
        rename_output_refs_in(other, from, to);
    }
}

/// Point every `{{node.<old>.output}}` in this node's own text at the new name.
///
/// The template-bearing fields `validate` walks for the same references. A
/// file-backed prompt or hint is out of reach: its text is in another file, and
/// `UnreachableOutputRef` still reports it on load.
fn rename_output_refs_in(node: &mut NodeFile, from: &NodeId, to: &NodeId) {
    let rewrite = |text: &mut String| *text = crate::rename_output_refs(text, from, to);
    match &mut node.kind {
        NodeKindFile::Agent {
            prompt, on_fail, ..
        } => {
            if let PromptSource::Prompt(text) = prompt {
                rewrite(text);
            }
            if let AgentFailFile::Retry {
                hint: HintSource::Hint(text),
                ..
            } = on_fail
            {
                rewrite(text);
            }
        }
        NodeKindFile::Command { run, on_fail } => {
            rewrite(run);
            if let GateFailFile::Repair { fix, .. } = on_fail {
                rewrite(fix);
            }
        }
        // An include hands an earlier node's output to the flow it splices in
        // through `inputs`, so a renamed node is renamed there too.
        NodeKindFile::Include { inputs, .. } => {
            for value in inputs.values_mut() {
                if let crate::input::InputValue::Text(text) = value {
                    rewrite(text);
                }
            }
        }
    }
}

/// Take `node` out, and out of everything that pointed at it — every `deps` and
/// every gate's `rerun`. The mirror of [`rename_node`].
pub fn remove_node(file: &mut FlowFile, node: &NodeId) {
    file.nodes.retain(|n| &n.id != node);
    for other in file.nodes.iter_mut() {
        other.deps.retain(|dep| dep != node);
        if let NodeKindFile::Command {
            on_fail: GateFailFile::Repair { rerun, .. },
            ..
        } = &mut other.kind
        {
            rerun.retain(|name| name != node);
        }
    }
}

/// How many nodes *outside* `going` would lose a reference if `going` were
/// removed.
///
/// A set question, not a sum: a node that depends on two of `going` is one
/// loser, and a node inside `going` is not a loser at all because it goes too.
pub fn dependents_outside(file: &FlowFile, going: &[NodeId]) -> usize {
    file.nodes
        .iter()
        .filter(|node| !going.contains(&node.id))
        .filter(|node| {
            let rerun = match &node.kind {
                NodeKindFile::Command {
                    on_fail: GateFailFile::Repair { rerun, .. },
                    ..
                } => rerun.as_slice(),
                _ => &[],
            };
            node.deps
                .iter()
                .chain(rerun.iter())
                .any(|name| going.contains(name))
        })
        .count()
}

/// Make `into` wait for `out_of`: the dep is recorded on `into`.
///
/// A link the file already has changes nothing, and so does a node the file
/// does not have — an editor's picture can be out of date by the time it lands.
pub fn connect(file: &mut FlowFile, out_of: &NodeId, into: &NodeId) {
    let Some(target) = file.nodes.iter_mut().find(|n| &n.id == into) else {
        return;
    };
    if target.deps.iter().any(|dep| dep == out_of) {
        return;
    }
    target.deps.push(out_of.clone());
}

/// Stop `into` waiting for `out_of` — the mirror of [`connect`], in the same
/// direction. Only that one dependency goes; a missing one changes nothing.
pub fn disconnect(file: &mut FlowFile, out_of: &NodeId, into: &NodeId) {
    let Some(target) = file.nodes.iter_mut().find(|n| &n.id == into) else {
        return;
    };
    target.deps.retain(|dep| dep != out_of);
}

/// What `node`, currently depending on `deps`, may link to next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkCandidates {
    /// Nodes it may add as a dependency without making a cycle, in file order.
    pub deps: Vec<NodeId>,
    /// Agent ancestors whose output its text may reference, in file order.
    pub outputs: Vec<NodeId>,
}

/// The links `node` could gain, given the `deps` it is about to have.
///
/// Read off the file as written rather than a built graph: an editor asks this
/// of a flow that may not load yet, so cycles end the walks by the visited set.
pub fn link_candidates(file: &FlowFile, node: &NodeId, deps: &[NodeId]) -> LinkCandidates {
    let mut ancestors: BTreeSet<NodeId> = deps.iter().cloned().collect();
    loop {
        let before = ancestors.len();
        for entry in &file.nodes {
            if ancestors.contains(&entry.id) {
                ancestors.extend(entry.deps.iter().cloned());
            }
        }
        if ancestors.len() == before {
            break;
        }
    }
    let mut descendants = BTreeSet::from([node.clone()]);
    loop {
        let before = descendants.len();
        for entry in &file.nodes {
            if entry.deps.iter().any(|dep| descendants.contains(dep)) {
                descendants.insert(entry.id.clone());
            }
        }
        if descendants.len() == before {
            break;
        }
    }
    let available = file
        .nodes
        .iter()
        .filter(|n| !descendants.contains(&n.id) && !deps.contains(&n.id))
        .map(|n| n.id.clone())
        .collect();
    let outputs = file
        .nodes
        .iter()
        .filter(|n| {
            n.id != *node
                && ancestors.contains(&n.id)
                && matches!(n.kind, NodeKindFile::Agent { .. })
        })
        .map(|n| n.id.clone())
        .collect();
    LinkCandidates {
        deps: available,
        outputs,
    }
}
