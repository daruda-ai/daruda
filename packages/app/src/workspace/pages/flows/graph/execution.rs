//! Read-only execution canvas using the editor's layout and card renderer.

use super::{
    build::build_canvas_graph,
    click::NodeClickPlugin,
    frame::FrameGraphPlugin,
    model::FlowGraphModel,
    node_ids::NodeIds,
    pins::PinSet,
    renderer::{self, CardFacts, FlowNodeRenderer, NODE_TYPE, card_for, flow_theme},
};
use crate::ui::flow_canvas::{BackgroundPlugin, FlowCanvas, GraphPlugin};
use crate::workspace::Workspace;
use daruda_flow::{NodeId, history::RunHistory};
use gpui::{App, AppContext as _, Context, Entity, Window};

pub(in crate::workspace) struct ExecutionGraph {
    pub canvas: Entity<FlowCanvas>,
    ids: NodeIds,
    measured: Option<gpui::Bounds<gpui::Pixels>>,
    surface: (gpui::Hsla, gpui::Hsla),
}

impl ExecutionGraph {
    pub fn new(
        history: &RunHistory,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Self> {
        let model = FlowGraphModel::from_flow(history.flow()?, Vec::new());
        let (mut graph, ids) = build_canvas_graph(&model, &PinSet::default());
        for (id, data) in Self::cards(history, &ids) {
            if let Some(card) = graph.get_node_mut(&id) {
                card.set_data(data);
            }
        }
        let tokens = crate::ui::theme::PaneSurfaceTokens::flow_graph(cx);
        let canvas = cx.new(|cx| {
            FlowCanvas::builder(graph, cx, window)
                .theme(flow_theme(&tokens))
                .node_renderer(
                    NODE_TYPE,
                    FlowNodeRenderer {
                        palette: renderer::CardPalette::of(&tokens),
                    },
                )
                .plugin(BackgroundPlugin::new())
                .plugin(super::execution_pan::ExecutionPanPlugin)
                .plugin(GraphPlugin::new())
                .plugin(NodeClickPlugin::new())
                .plugin(FrameGraphPlugin::new())
                .build()
        });
        Some(Self {
            canvas,
            ids,
            measured: None,
            surface: (tokens.background, tokens.foreground),
        })
    }

    fn cards(
        history: &RunHistory,
        ids: &NodeIds,
    ) -> Vec<(crate::ui::flow_canvas::CanvasNodeId, serde_json::Value)> {
        let Some(flow) = history.flow() else {
            return Vec::new();
        };
        let model = FlowGraphModel::from_flow(flow, Vec::new());
        let mut cards = Vec::new();
        for node in &model.nodes {
            use crate::runs::NodeRunState;
            use daruda_flow::history::NodeStatus;
            let run = match history.node_status(&node.id) {
                NodeStatus::Running { attempt } => NodeRunState::Running { attempt },
                NodeStatus::Passed | NodeStatus::Pinned => NodeRunState::Passed,
                NodeStatus::Failed => NodeRunState::Failed,
                NodeStatus::Fixing => NodeRunState::Fixing,
                NodeStatus::Pending | NodeStatus::Canceled | NodeStatus::Interrupted => {
                    NodeRunState::Pending
                }
            };
            if let Some(id) = ids.canvas(&node.id) {
                let mut data = card_for(
                    node,
                    CardFacts {
                        run,
                        pinned: false,
                        issues: 0,
                        unpinned: None,
                    },
                );
                data.policy.clear();
                let latest = history.attempts(&node.id).last().copied();
                let duration = latest
                    .and_then(|(_, seq)| history.attempt(&node.id, seq))
                    .map(|a| format!("{:.1}s", a.took.as_secs_f64()));
                data.meta = match &node.kind {
                    super::model::GraphNodeKind::Agent { agent, .. } => match duration {
                        Some(duration) => format!("{} · {duration}", agent.id),
                        None => agent.id.clone(),
                    },
                    // A run's graph is expanded (`from_flow`), so it draws no
                    // include card; the arm is the gate's answer for one.
                    super::model::GraphNodeKind::Gate { .. }
                    | super::model::GraphNodeKind::Include { .. } => duration.unwrap_or_default(),
                };
                cards.push((id, serde_json::to_value(data).unwrap_or_default()));
            }
        }
        cards
    }

    pub fn refresh(&self, history: &RunHistory, cx: &mut Context<Workspace>) {
        let cards = Self::cards(history, &self.ids);
        self.canvas.update(cx, |canvas, cx| {
            canvas.dispatch_command(super::commands::StampCards { cards }, cx);
        });
    }

    pub fn matches_theme(&self, cx: &App) -> bool {
        let tokens = crate::ui::theme::PaneSurfaceTokens::flow_graph(cx);
        self.surface == (tokens.background, tokens.foreground)
    }

    pub fn select(&self, node: &NodeId, cx: &mut Context<Workspace>) {
        if let Some(node) = self.ids.canvas(node) {
            self.canvas.update(cx, |canvas, cx| {
                if !canvas.graph().selected_node().contains(&node) {
                    canvas.dispatch_command(super::commands::SelectNode { node }, cx);
                }
            });
        }
    }

    pub fn needs_layout_repaint(&mut self, cx: &App) -> bool {
        let Some(bounds) = self.canvas.read(cx).viewport().window_bounds() else {
            return false;
        };
        if self.measured == Some(bounds) {
            return false;
        }
        self.measured = Some(bounds);
        true
    }

    pub fn selected(&self, cx: &App) -> Option<NodeId> {
        self.canvas
            .read(cx)
            .graph()
            .selected_node()
            .iter()
            .next()
            .and_then(|id| self.ids.flow(*id))
            .cloned()
    }
}

#[cfg(test)]
mod tests;
