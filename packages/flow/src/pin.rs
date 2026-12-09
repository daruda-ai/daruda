//! Pinned nodes: which outputs an editor will reuse instead of running, when
//! an edit makes that stop being true, and where a pinned output is read from.
//!
//! A pin belongs to the person editing, not to the flow file — writing one into
//! a committed file would tell every other reader to skip a node they have
//! never run. Nothing here writes to disk.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::NodeId;
use crate::model::{Flow, NodeKind};
use crate::parse::{FlowFile, parse_flow_file};
use crate::request::PinnedOutput;

/// The nodes whose output is pinned, in the file's own vocabulary.
///
/// A set rather than a list: pinning twice is pinning, and the order a person
/// clicked in says nothing about the run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinSet {
    nodes: BTreeSet<NodeId>,
}

impl PinSet {
    pub fn contains(&self, node: &NodeId) -> bool {
        self.nodes.contains(node)
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Every pinned node, sorted. What a run is handed.
    pub fn to_vec(&self) -> Vec<NodeId> {
        self.nodes.iter().cloned().collect()
    }

    /// Pin `nodes`, or unpin them if every one is already pinned.
    ///
    /// "All of them" rather than "any of them" makes a press over a half-pinned
    /// group finish the job instead of undoing the half that was done.
    pub fn toggle(&mut self, nodes: &[NodeId]) {
        if nodes.iter().all(|node| self.nodes.contains(node)) {
            for node in nodes {
                self.nodes.remove(node);
            }
        } else {
            self.nodes.extend(nodes.iter().cloned());
        }
    }

    pub fn remove(&mut self, node: &NodeId) {
        self.nodes.remove(node);
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
    }
}

/// Why a pin stopped holding.
///
/// Three things can change what a node would produce — its own definition,
/// something upstream of it, and the axes every node inherits — and a person
/// who has just edited one of them is owed which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinDropped {
    /// This node's own lines changed.
    NodeChanged,
    /// It is not in the file any more.
    NodeGone,
    /// A node it depends on changed, so what this one reads has.
    UpstreamChanged { node: NodeId },
    /// `defaults` or `profiles` — what an unstated axis resolves to.
    InheritedAxesChanged,
    /// One of the two texts could not be compared against.
    Unreadable,
    /// The run that produced the output is not there any more — swept, or
    /// deleted by hand. Not an edit's doing, so [`surviving`] never says it;
    /// a host says it when a run's pins do not resolve.
    SourceGone,
}

/// What became of a set of pins across an edit.
pub struct Surviving {
    pub kept: PinSet,
    /// In the file's order, so the same edit reads the same way twice.
    pub dropped: Vec<(NodeId, PinDropped)>,
}

/// The pins that still hold after the file went from `was` to `now`: those
/// whose node **and every ancestor** read the same, since a node reads its
/// ancestors' outputs. `defaults` and `profiles` count as every node's own
/// definition. Text that does not parse, either side, clears the lot.
pub fn surviving(pins: &PinSet, was: Option<&str>, now: &str) -> Surviving {
    // Most sets are empty — no reason to parse two files to answer that.
    if pins.is_empty() {
        return Surviving {
            kept: PinSet::default(),
            dropped: Vec::new(),
        };
    }
    let all_dropped = |why: PinDropped| Surviving {
        kept: PinSet::default(),
        dropped: pins
            .nodes
            .iter()
            .map(|id| (id.clone(), why.clone()))
            .collect(),
    };
    let (Some(was), Ok(now)) = (
        was.and_then(|t| parse_flow_file(t).ok()),
        parse_flow_file(now),
    ) else {
        return all_dropped(PinDropped::Unreadable);
    };
    if was.defaults != now.defaults || was.profiles != now.profiles {
        return all_dropped(PinDropped::InheritedAxesChanged);
    }
    let verdict = |id: &NodeId| -> Option<PinDropped> {
        let before = was.nodes.iter().find(|n| &n.id == id);
        let after = now.nodes.iter().find(|n| &n.id == id);
        match (before, after) {
            (_, None) => return Some(PinDropped::NodeGone),
            (Some(a), Some(b)) if a != b => return Some(PinDropped::NodeChanged),
            // Arrived since the last text, so there is no "what it produced
            // last time" for the pin to be about.
            (None, Some(_)) => return Some(PinDropped::NodeChanged),
            _ => {}
        }
        // Sorted, so the reason names the same ancestor every time.
        with_ancestors(&now, id).into_iter().find_map(|up| {
            let before = was.nodes.iter().find(|n| n.id == up);
            let after = now.nodes.iter().find(|n| n.id == up);
            (before != after).then_some(PinDropped::UpstreamChanged { node: up })
        })
    };
    let mut kept = BTreeSet::new();
    let mut dropped = Vec::new();
    for id in &pins.nodes {
        match verdict(id) {
            Some(why) => dropped.push((id.clone(), why)),
            None => {
                kept.insert(id.clone());
            }
        }
    }
    Surviving {
        kept: PinSet { nodes: kept },
        dropped,
    }
}

/// Everything `id` transitively depends on, read off `deps` in the parsed file.
///
/// Not [`crate::graph::FlowGraph`]: this runs on text that may not load, so a
/// `deps` cycle ends by the visited set and a missing dep is simply not walked.
fn with_ancestors(file: &FlowFile, id: &NodeId) -> BTreeSet<NodeId> {
    let mut seen = BTreeSet::new();
    let mut pending = vec![id.clone()];
    while let Some(next) = pending.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        if let Some(node) = file.nodes.iter().find(|n| n.id == next) {
            pending.extend(node.deps.iter().cloned());
        }
    }
    seen.remove(id);
    seen
}

/// What each pin turned into: a file to copy, or nothing.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ResolvedPins {
    pub reuse: Vec<PinnedOutput>,
    /// Pins with nowhere to read from. Kept apart rather than dropped: sending
    /// one would have the request refuse the *whole* run, and swallowing it
    /// would charge for a node the person said not to, without saying why.
    pub unavailable: Vec<NodeId>,
}

impl ResolvedPins {
    /// Every pin unavailable: there is no run to read from.
    pub fn none_of(pinned: &[NodeId]) -> Self {
        Self {
            reuse: Vec::new(),
            unavailable: pinned.to_vec(),
        }
    }
}

/// Resolve `pinned` against the finished run in `run_dir`, for the flow `now`.
///
/// A pin resolves only when the run passed the node and its `run.yaml`
/// describes the whole resolved node the way `now` does: matching the output
/// path alone would reuse another flow's `design.md` from the same directory.
pub fn resolve_in_run(pinned: &[NodeId], now: &Flow, run_dir: &Path) -> ResolvedPins {
    // The run's spec, read the way the run itself was: `run.yaml` records the
    // resolved flow, so it takes no profile of its own.
    let Ok(spec) = std::fs::read_to_string(run_dir.join(crate::resume::RUN_SPEC_FILE)) else {
        return ResolvedPins::none_of(pinned);
    };
    let Ok(then) = crate::load(&spec, None) else {
        return ResolvedPins::none_of(pinned);
    };
    let passed: HashSet<NodeId> = crate::run_log::reader::read(run_dir)
        .passed
        .into_iter()
        .collect();

    let mut resolved = ResolvedPins::default();
    for id in pinned {
        match reusable_output(then.flow(), now, id) {
            Some(relative) if passed.contains(id) => {
                let from = run_dir.join(relative);
                if from.is_file() {
                    resolved.reuse.push(PinnedOutput {
                        node: id.clone(),
                        from,
                    });
                    continue;
                }
                resolved.unavailable.push(id.clone());
            }
            _ => resolved.unavailable.push(id.clone()),
        }
    }
    resolved
}

/// The output `id` owes, when the run that produced it described the node the
/// way this flow does. `None` the moment the two disagree — including when
/// either side has no such node at all.
fn reusable_output(then: &Flow, now: &Flow, id: &NodeId) -> Option<PathBuf> {
    let find = |flow: &Flow| flow.nodes.iter().find(|node| &node.id == id).cloned();
    let (then, now) = (find(then)?, find(now)?);
    if then != now {
        return None;
    }
    match now.kind {
        NodeKind::Agent(body) => Some(body.output),
        NodeKind::Command { .. } => None,
    }
}
