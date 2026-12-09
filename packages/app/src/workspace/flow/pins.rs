//! Where a pinned node's finished output comes from.
//!
//! A pin names a node; the engine wants a file. Closing that gap needs a
//! *finished run* to read from, and the only witness to one is disk: a run
//! handle is dropped the moment the run ends (`flow/runs.rs`), so nothing in
//! memory can answer this afterwards — including after a restart.
//!
//! **The newest run is the whole answer.** That is not a shortcut: the engine
//! copies every pinned output into the new run's directory before its first
//! node, so a run started with pins accumulates them, and the last run holds
//! everything the one before it held. Reaching further back would be reading a
//! file the flow has since moved past, with nothing on screen saying so.

use std::path::Path;

use daruda_flow::NodeId;
use daruda_flow::pin::ResolvedPins;
use daruda_flow::request::PinnedOutput;
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use gpui::Context;

use crate::surface::strings as s;
use crate::workspace::Workspace;

/// Resolve `pinned` against `run_dir`, the run expected to hold their outputs,
/// for the flow `flow_text` as this lane's include scopes resolve it.
///
/// The rule — the run passed the node and its spec describes it the way this
/// flow does — is `daruda_flow::pin::resolve_in_run`; this only loads the flow
/// the way the run will.
pub(in crate::workspace) fn resolve_in(
    pinned: &[NodeId],
    flow_text: &str,
    profile: Option<&str>,
    sources: Option<&super::paths::FlowSources>,
    run_dir: Option<&Path>,
) -> ResolvedPins {
    let Some(run_dir) = run_dir else {
        return ResolvedPins::none_of(pinned);
    };
    let Ok(now) = super::include::load_flow(flow_text, profile, sources) else {
        return ResolvedPins::none_of(pinned);
    };
    daruda_flow::pin::resolve_in_run(pinned, now.flow(), run_dir)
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
        let newest = self
            .lane_for(lane)
            .and_then(|l| super::history::newest_run_dir(&super::paths::runs_dir(&l.path)));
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
