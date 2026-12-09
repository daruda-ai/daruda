//! Where a pinned node's finished output comes from.
//!
//! A pin names a node; the engine wants a file. Closing that gap needs a
//! *finished run* to read from, and the only witness to one is disk: a run
//! handle is dropped the moment the run ends (`flow_runs.rs`), so nothing in
//! memory can answer this afterwards — including after a restart.
//!
//! **The newest run is the whole answer.** That is not a shortcut: the engine
//! copies every pinned output into the new run's directory before its first
//! node, so a run started with pins accumulates them, and the last run holds
//! everything the one before it held. Reaching further back would be reading a
//! file the flow has since moved past, with nothing on screen saying so.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use daruda_flow::NodeId;

/// The resolved spec every run directory holds — what says which flow it was.
const RUN_SPEC: &str = "run.yaml";
use daruda_flow::request::PinnedOutput;
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use gpui::Context;

use super::Workspace;
use crate::surface::strings as s;

/// What each pin turned into: a file to copy, or nothing.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::workspace) struct ResolvedPins {
    pub reuse: Vec<PinnedOutput>,
    /// Pins with nowhere to read from. Kept apart rather than dropped inside
    /// the loop because sending one of these would have `validate_request`
    /// refuse the *whole* run, and swallowing it silently would charge for a
    /// node the person had said not to charge for without saying why.
    pub unavailable: Vec<NodeId>,
}

/// Resolve `pinned` against `run_dir`, the run expected to hold their outputs.
///
/// A pin resolves only when the run's own spec still describes that node the
/// way this flow does. Matching on the id and the output path alone was wrong
/// and quietly so: two flows in one lane can both declare `design ->
/// design.md`, and the newest run in the lane is not necessarily a run of
/// *this* flow — so a pin would copy an unrelated output in and skip the node
/// with nothing said.
///
/// `run.yaml` is that spec, and it is resolved, so both sides go through
/// `load` and the comparison is of resolved nodes. Deliberately the whole
/// node and not just its prompt: the pane clears a pin on any change to its
/// node's definition (`pages::flows::graph::pins::surviving`), and one rule that
/// both places share beats two that nearly agree.
pub(in crate::workspace) fn resolve_in(
    pinned: &[NodeId],
    flow_text: &str,
    profile: Option<&str>,
    sources: Option<&super::flow_paths::FlowSources>,
    run_dir: Option<&Path>,
) -> ResolvedPins {
    let unavailable = || ResolvedPins {
        reuse: Vec::new(),
        unavailable: pinned.to_vec(),
    };
    let Some(run_dir) = run_dir else {
        return unavailable();
    };
    // The run's spec, read the way the run itself was: `run.yaml` records the
    // resolved flow, so it takes no profile of its own.
    let Ok(spec) = std::fs::read_to_string(run_dir.join(RUN_SPEC)) else {
        return unavailable();
    };
    let (Ok(then), Ok(now)) = (
        daruda_flow::load(&spec, None),
        super::flow_include::load_flow(flow_text, profile, sources),
    ) else {
        return unavailable();
    };
    let passed: HashSet<NodeId> = daruda_flow::run_log::reader::read(run_dir)
        .passed
        .into_iter()
        .collect();

    let mut resolved = ResolvedPins::default();
    for id in pinned {
        match reusable_output(then.flow(), now.flow(), id) {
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
fn reusable_output(
    then: &daruda_flow::model::Flow,
    now: &daruda_flow::model::Flow,
    id: &NodeId,
) -> Option<PathBuf> {
    let find =
        |flow: &daruda_flow::model::Flow| flow.nodes.iter().find(|node| &node.id == id).cloned();
    let (then, now) = (find(then)?, find(now)?);
    if then != now {
        return None;
    }
    match now.kind {
        daruda_flow::model::NodeKind::Agent(body) => Some(body.output),
        daruda_flow::model::NodeKind::Command { .. } => None,
    }
}

impl Workspace {
    /// Turn this lane's pins into outputs the engine can copy, and say what
    /// could not be honoured.
    ///
    /// Read at the Run that asks for it, beside the flow file it resolves
    /// against — only the newest run directory's name, not the history the
    /// panel lists.
    pub(in crate::workspace) fn resolve_flow_pins(
        &mut self,
        lane: daruda_store::project::LaneRef,
        flow_path: &Path,
        profile: Option<&str>,
        pinned: &[NodeId],
        cx: &mut Context<Self>,
    ) -> Vec<PinnedOutput> {
        if pinned.is_empty() {
            return Vec::new();
        }
        // `lane`'s own history, not the active worktree's: a pinned input is a
        // previous run's output, and runs belong to the worktree they ran in.
        let newest = self.lane_for(lane).and_then(|l| {
            super::flow_history::newest_run_dir(&super::flow_paths::runs_dir(&l.path))
        });
        let text = std::fs::read_to_string(flow_path).unwrap_or_default();
        let sources = self.flow_sources_for(lane);
        let resolved = resolve_in(pinned, &text, profile, sources.as_ref(), newest.as_deref());
        if !resolved.unavailable.is_empty() {
            self.report_error(
                ErrorReport::new(s::flow::pin_unavailable(&resolved.unavailable))
                    .severity(ErrorSeverity::Warning)
                    .dedup("flow.pin_unavailable")
                    .at(file!(), line!())
                    .build(),
                cx,
            );
            // The toast is dismissed in a moment; the card is not. A pin left
            // set after the source it named is gone keeps drawing as reused
            // and keeps paying for the node underneath it.
            self.forget_pins(flow_path, &resolved.unavailable, cx);
        }
        resolved.reuse
    }
}

impl Workspace {
    /// Clear `nodes` from the graph drawing `flow_path`, if one is open.
    ///
    /// Nothing to do when it is not: pins live in the graph, so a flow run from
    /// the picker with no canvas open has none to forget.
    fn forget_pins(&mut self, flow_path: &Path, nodes: &[NodeId], cx: &mut Context<Self>) {
        let Some((_, _, view)) = self.open_graph_of(flow_path, cx) else {
            return;
        };
        view.update(cx, |view, cx| view.drop_pins(nodes, cx));
    }
}

#[cfg(test)]
mod tests;
