//! A flow, in the shape the canvas draws it. Pure — no GPUI, no vendor
//! types — so the mapping is testable on its own.
//!
//! The model carries *data*, not wording. Formatting an axis into
//! `claude · effort high · 10m` belongs to the renderer, which is also the
//! only layer allowed to reach `surface::strings`.

use std::path::PathBuf;
use std::time::Duration;

use daruda_flow::NodeId;
use daruda_flow::model::{AgentFail, Flow, GateFail, NodeKind, Prompt};

/// Nodes and the two kinds of line between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FlowGraphModel {
    pub nodes: Vec<GraphNode>,
    /// `deps` — execution order. Drawn as the canvas's own edges.
    pub deps: Vec<GraphEdge>,
    /// A gate's `rerun` — nodes it sends back to be re-derived.
    ///
    /// **Not a dependency.** In the model this lives inside
    /// `GateFail::Repair`, so it is drawn as an overlay rather than as a
    /// graph edge; giving it an `Edge` would put it in the same visual
    /// vocabulary as `deps` and say the wrong thing.
    pub rerun: Vec<GraphEdge>,
    /// What the engine's graph-dependent rules refuse about this flow.
    ///
    /// Carried rather than turned into a refusal, because they are about a
    /// flow that resolved and whose graph built — so the cards can be drawn
    /// and the ones at fault can say so. The run still refuses it: the engine
    /// asks `load`, which is `inspect` plus that refusal.
    pub issues: Vec<daruda_flow::error::ValidationIssue>,
    /// The node ids a run of this flow reports on, in the flow's order. The
    /// drawn ids, except where an include's card stands for its members.
    pub run_ids: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) struct GraphEdge {
    pub from: NodeId,
    pub to: NodeId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) struct GraphNode {
    pub id: NodeId,
    pub kind: GraphNodeKind,
    /// Where this node runs, relative to the run directory. `None` is that
    /// directory itself — which is also what lets two nodes overlap.
    pub cwd: Option<PathBuf>,
    pub fail: FailPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) enum GraphNodeKind {
    Agent {
        agent: AgentAxes,
        prompt: PromptSummary,
        output: PathBuf,
        timeout: Duration,
    },
    /// A shell line whose exit code is the verdict.
    Gate { run: String, timeout: Duration },
    /// Another flow's nodes, drawn as the one node the file wrote. Only the
    /// editor's picture has one ([`FlowGraphModel::collapsed`]); a run's
    /// graph shows what was expanded.
    Include {
        flow: String,
        profile: Option<String>,
        /// The ids its nodes run under, which a run reports them by.
        members: Vec<NodeId>,
    },
}

/// The agent axes worth seeing without opening the node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) struct AgentAxes {
    pub id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) enum PromptSummary {
    /// First line of an inline prompt — the card has one line to spend.
    Inline(String),
    File(PathBuf),
}

/// What the node does when it fails, in the terms the card shows.
///
/// A gate that repairs says so even when `rerun` is empty: an empty set
/// re-runs the gate alone, which is a real policy and not the absence of
/// one, and no edge would otherwise reveal it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) enum FailPolicy {
    Halt,
    Retry {
        max_attempts: u32,
    },
    Repair {
        max_attempts: u32,
        rerun_count: usize,
    },
}

pub(in crate::workspace) use crate::runs::{NodeRunState, RunColouring};

impl FlowGraphModel {
    pub(super) fn from_flow(flow: &Flow, issues: Vec<daruda_flow::error::ValidationIssue>) -> Self {
        let mut deps = Vec::new();
        let mut rerun = Vec::new();
        let nodes: Vec<GraphNode> = flow
            .nodes
            .iter()
            .map(|node| {
                for dep in &node.deps {
                    deps.push(GraphEdge {
                        from: dep.clone(),
                        to: node.id.clone(),
                    });
                }
                if let NodeKind::Command {
                    on_fail: GateFail::Repair { rerun: members, .. },
                    ..
                } = &node.kind
                {
                    for member in members {
                        rerun.push(GraphEdge {
                            from: node.id.clone(),
                            to: member.clone(),
                        });
                    }
                }
                GraphNode {
                    id: node.id.clone(),
                    kind: kind_of(node),
                    cwd: node.cwd.clone(),
                    fail: fail_of(&node.kind),
                }
            })
            .collect();
        let run_ids = nodes
            .iter()
            .map(|node: &GraphNode| node.id.clone())
            .collect();
        Self {
            nodes,
            deps,
            rerun,
            issues,
            run_ids,
        }
    }

    /// The editor's picture of `loaded`: each `include` the one node the file
    /// wrote, standing for the members it expanded into. Lines into or out of
    /// a member are drawn to the include; lines between members are not drawn,
    /// and an issue about a member is the include's.
    pub(super) fn collapsed(
        loaded: &daruda_flow::LoadedFlow,
        issues: Vec<daruda_flow::error::ValidationIssue>,
    ) -> Self {
        let mut model = Self::from_flow(loaded.flow(), issues);
        let sites = loaded.includes();
        if sites.is_empty() {
            return model;
        }
        let owner: std::collections::HashMap<&NodeId, &daruda_flow::IncludeSite> = sites
            .iter()
            .flat_map(|site| site.members.iter().map(move |member| (member, site)))
            .collect();
        let card = |id: &NodeId| {
            owner
                .get(id)
                .map_or_else(|| id.clone(), |site| site.id.clone())
        };

        let mut nodes = Vec::with_capacity(model.nodes.len());
        for node in model.nodes {
            match owner.get(&node.id) {
                None => nodes.push(node),
                // Members were spliced in where the include stood, so the
                // first one is where its card goes.
                Some(site) if site.members.first() == Some(&node.id) => nodes.push(GraphNode {
                    id: site.id.clone(),
                    kind: GraphNodeKind::Include {
                        flow: site.flow.clone(),
                        profile: site.profile.clone(),
                        members: site.members.clone(),
                    },
                    cwd: None,
                    fail: FailPolicy::Halt,
                }),
                Some(_) => {}
            }
        }
        let fold = |edges: Vec<GraphEdge>| {
            let mut folded: Vec<GraphEdge> = Vec::new();
            for edge in edges {
                let edge = GraphEdge {
                    from: card(&edge.from),
                    to: card(&edge.to),
                };
                if edge.from != edge.to && !folded.contains(&edge) {
                    folded.push(edge);
                }
            }
            folded
        };
        model.deps = fold(std::mem::take(&mut model.deps));
        model.rerun = fold(std::mem::take(&mut model.rerun));
        for issue in &mut model.issues {
            if let Some(node) = issue.node.as_mut() {
                *node = card(node);
            }
        }
        model.nodes = nodes;
        model
    }

    /// Whether `node` is an include's card, which stands for nodes the run
    /// knows by other ids — so it cannot be where a run stops.
    pub(in crate::workspace) fn is_include(&self, node: &NodeId) -> bool {
        self.nodes
            .iter()
            .any(|n| &n.id == node && matches!(n.kind, GraphNodeKind::Include { .. }))
    }

    /// How many refusals name `node`. Flow-level ones — a cycle, an unknown
    /// version — name none, and stay in the banner where the whole sentence
    /// is readable.
    pub(in crate::workspace) fn issues_naming(&self, node: &NodeId) -> usize {
        self.issues
            .iter()
            .filter(|issue| issue.node.as_ref() == Some(node))
            .count()
    }
}

fn kind_of(node: &daruda_flow::model::Node) -> GraphNodeKind {
    match &node.kind {
        NodeKind::Agent(body) => GraphNodeKind::Agent {
            agent: AgentAxes {
                id: body.agent.id.clone(),
                model: body.agent.model.clone(),
                effort: body.agent.effort.clone(),
                mode: body.agent.mode.clone(),
            },
            prompt: match &body.prompt {
                Prompt::Inline(text) => PromptSummary::Inline(first_line(text)),
                Prompt::File(path) => PromptSummary::File(path.clone()),
            },
            output: body.output.clone(),
            timeout: node.timeout,
        },
        NodeKind::Command { run, .. } => GraphNodeKind::Gate {
            run: run.clone(),
            timeout: node.timeout,
        },
    }
}

fn fail_of(kind: &NodeKind) -> FailPolicy {
    match kind {
        // Two levels for the agent arm rather than one nested pattern: its
        // body is boxed, and a box cannot be matched through.
        NodeKind::Agent(body) => match &body.on_fail {
            AgentFail::Halt => FailPolicy::Halt,
            AgentFail::Retry { max_attempts, .. } => FailPolicy::Retry {
                max_attempts: *max_attempts,
            },
        },
        NodeKind::Command {
            on_fail: GateFail::Halt,
            ..
        } => FailPolicy::Halt,
        NodeKind::Command {
            on_fail:
                GateFail::Repair {
                    max_attempts,
                    rerun,
                    ..
                },
            ..
        } => FailPolicy::Repair {
            max_attempts: *max_attempts,
            rerun_count: rerun.len(),
        },
    }
}

/// The card has one line for a prompt, and a prompt is prose that usually
/// opens with the instruction worth seeing.
fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests;
