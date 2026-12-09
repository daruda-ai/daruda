//! The Flows page's detail: the one flow graph or past run the window holds.
//!
//! It belongs to no lane's tabs, but it runs in one — the worktree the page
//! was browsing when it opened. Running, validating and a run's colours all
//! use that lane, so switching worktrees under it changes none of them.

use daruda_store::project::{FlowDetailTarget, LaneRef};
use std::path::PathBuf;

use gpui::{App, Context, Entity, SharedString, Window};

use crate::workspace::Workspace;
use crate::workspace::pages::flows::graph::FlowGraphView;

/// Names the Flows page's detail. Never reused, so a callback holding an
/// older one finds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::workspace) struct FlowDetailId(pub u64);

pub(in crate::workspace) enum FlowDetailBody {
    /// The view holds the file's path; nothing here mirrors it.
    Graph(Entity<FlowGraphView>),
    /// A past run, read-only.
    Run(RunDetail),
}

#[derive(Clone)]
pub(in crate::workspace) struct FlowReturn {
    pub id: FlowDetailId,
    pub lane: LaneRef,
    pub view: Entity<FlowGraphView>,
    pub browser: crate::workspace::flow::browser::FlowBrowserState,
}

pub(in crate::workspace) struct RunDetail {
    pub return_to: Option<FlowReturn>,
    pub dir: PathBuf,
    /// When it started, as the history worded it. Empty when the history no
    /// longer lists it.
    pub started: SharedString,
    pub(super) report: super::run_report::ReportState,
    pub execution: Box<super::execution_detail::ExecutionDetail>,
}

pub(in crate::workspace) use super::run_report::RunReport;

pub(in crate::workspace) struct FlowDetail {
    pub id: FlowDetailId,
    pub lane: LaneRef,
    pub body: FlowDetailBody,
}

/// At most one detail: opening another goes through the leave guard first.
#[derive(Default)]
pub(in crate::workspace) struct FlowsPage {
    pub detail: Option<FlowDetail>,
    /// The epoch of the run-history lookup in flight; a result whose epoch
    /// no longer matches lands on nothing.
    history_request: Option<u64>,
    /// Owned by `start_navigation`.
    pub(super) pending_start: Option<super::start_navigation::PendingFlowStart>,
}

impl FlowsPage {
    /// A run-history lookup tagged `epoch` is starting; it replaces any
    /// earlier one.
    pub(in crate::workspace) fn begin_history_request(&mut self, epoch: u64) {
        self.history_request = Some(epoch);
    }

    /// The lookup `epoch` has landed. `true` when it is still the one in
    /// flight, which it then stops being.
    pub(in crate::workspace) fn settle_history_request(&mut self, epoch: u64) -> bool {
        if self.history_request != Some(epoch) {
            return false;
        }
        self.history_request = None;
        true
    }

    /// Abandon the history lookup in flight, if any.
    pub(in crate::workspace) fn drop_history_request(&mut self) {
        self.history_request = None;
    }

    /// The view changed under both pending navigations: the history lookup
    /// and the start a successful run would follow are abandoned together.
    pub(in crate::workspace) fn abandon_navigation(&mut self) {
        self.history_request = None;
        self.pending_start = None;
    }
}

impl Workspace {
    /// The detail the Flows page holds, if any.
    pub(in crate::workspace) fn flow_detail_id(&self) -> Option<FlowDetailId> {
        self.pages.flows.detail.as_ref().map(|detail| detail.id)
    }

    /// The graph detail `id` names, with the lane it runs in. `None` once
    /// `id` is no longer the page's detail.
    pub(in crate::workspace) fn flow_graph(
        &self,
        id: FlowDetailId,
    ) -> Option<(LaneRef, Entity<FlowGraphView>)> {
        let (held, lane, view) = self.open_graph()?;
        (held == id).then_some((lane, view))
    }

    /// The open graph, whatever its id — for what reaches it by file or by
    /// run rather than by the id a gesture carries.
    pub(in crate::workspace) fn open_graph(
        &self,
    ) -> Option<(FlowDetailId, LaneRef, Entity<FlowGraphView>)> {
        let detail = self.pages.flows.detail.as_ref()?;
        match &detail.body {
            FlowDetailBody::Graph(view) => Some((detail.id, detail.lane, view.clone())),
            FlowDetailBody::Run(run) => run
                .return_to
                .as_ref()
                .map(|parent| (parent.id, parent.lane, parent.view.clone())),
        }
    }

    /// The open graph when it draws `path`.
    pub(in crate::workspace) fn open_graph_of(
        &self,
        path: &std::path::Path,
        cx: &App,
    ) -> Option<(FlowDetailId, LaneRef, Entity<FlowGraphView>)> {
        self.open_graph()
            .filter(|(_, _, view)| view.read(cx).path() == path)
    }

    /// The lane `view` runs in, while it is still the page's graph.
    pub(in crate::workspace) fn graph_lane(&self, view: &Entity<FlowGraphView>) -> Option<LaneRef> {
        self.open_graph()
            .filter(|(_, _, open)| open == view)
            .map(|(_, lane, _)| lane)
    }

    /// What the detail shows, as the workspace file records it.
    pub(in crate::workspace) fn flow_detail_target(&self, cx: &App) -> Option<FlowDetailTarget> {
        let detail = self.pages.flows.detail.as_ref()?;
        let project = self.projects.get(detail.lane.project)?.uuid;
        let lane = detail.lane.lane;
        Some(match &detail.body {
            FlowDetailBody::Graph(view) => FlowDetailTarget::Graph {
                project,
                lane,
                path: view.read(cx).path().to_path_buf(),
            },
            FlowDetailBody::Run(run) => FlowDetailTarget::Run {
                project,
                lane,
                dir: run.dir.clone(),
            },
        })
    }

    /// Reopen the detail a saved workspace showed. A worktree that is gone
    /// leaves the page on its list; a file that is gone still opens, and says
    /// so.
    pub(in crate::workspace) fn restore_flow_detail(
        &mut self,
        target: &FlowDetailTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (FlowDetailTarget::Graph { project, lane, .. }
        | FlowDetailTarget::Run { project, lane, .. }) = target;
        let Some(project) = self.project_by_uuid(*project).map(|p| p.id) else {
            return;
        };
        let lane = LaneRef {
            project,
            lane: *lane,
        };
        if self.lane_for(lane).is_none() {
            return;
        }
        match target {
            FlowDetailTarget::Graph { path, .. } => {
                self.install_flow_graph(lane, path, window, cx);
            }
            FlowDetailTarget::Run { dir, .. } => self.install_run_detail(lane, dir.clone(), cx),
        }
        if self.active_page() == Some(super::super::Page::Flows) {
            self.reveal_page_project(project, cx);
        }
    }

    /// Close the detail once the worktree it runs in is gone — removed, or
    /// its project closed. Unsaved edits go with it, as that lane's own file
    /// panes do. Idempotent, so every path that drops lanes calls it.
    pub(in crate::workspace) fn drop_flow_detail_of_gone_lane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(detail) = &self.pages.flows.detail else {
            return;
        };
        if self.lane_for(detail.lane).is_some() {
            return;
        }
        let id = crate::workspace::pages::detail::PageDetailId::from(detail.id);
        self.drop_gone_detail(id, window, cx);
        self.respawn_flow_watcher(cx);
    }

    /// Follow a lane discovery gave a new id.
    pub(in crate::workspace) fn rekey_flow_detail_lane(&mut self, from: LaneRef, to: LaneRef) {
        if let Some(detail) = self.pages.flows.detail.as_mut()
            && detail.lane == from
        {
            detail.lane = to;
            if let FlowDetailBody::Run(run) = &mut detail.body
                && let Some(parent) = &mut run.return_to
                && parent.lane == from
            {
                parent.lane = to;
            }
        }
    }
}

impl FlowsPage {
    pub(super) fn run(&self, id: FlowDetailId) -> Option<&RunDetail> {
        match &self.detail.as_ref().filter(|d| d.id == id)?.body {
            FlowDetailBody::Run(run) => Some(run),
            FlowDetailBody::Graph(_) => None,
        }
    }
    pub(super) fn run_mut(&mut self, id: FlowDetailId) -> Option<&mut RunDetail> {
        match &mut self.detail.as_mut().filter(|d| d.id == id)?.body {
            FlowDetailBody::Run(run) => Some(run),
            FlowDetailBody::Graph(_) => None,
        }
    }
}

impl RunDetail {
    pub(in crate::workspace) fn report(&self) -> &RunReport {
        self.report.content()
    }
}
