//! Snapshot-only status and toggle for the workspace's orchestrator.

use daruda_terminal::ux::theme as metrics;
use gpui::{AnyElement, App, IntoElement, SharedString, WeakEntity, div, prelude::*, px};

use crate::surface::strings as s;
use crate::ui::{button_status_pill_bare, theme};
use crate::workspace::Workspace;
use daruda_chat::view::{ActivityState, AgentSessionStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum OrchestratorChipState {
    /// Configured, but no session yet — what the chip shows from launch.
    ///
    /// The session stays lazy (an agent process is not spent on a day nobody
    /// asks for one); only the chip is eager, and clicking it is the
    /// desktop's way to start one.
    NotStarted,
    Idle,
    Working,
    AwaitingPermission,
    AwaitingAnswer,
    Failed,
}

impl OrchestratorChipState {
    pub(in crate::workspace) fn from_activity(
        activity: ActivityState,
        status: &AgentSessionStatus,
    ) -> Self {
        if matches!(status, AgentSessionStatus::Error { .. }) {
            return Self::Failed;
        }
        match activity {
            ActivityState::Idle => Self::Idle,
            ActivityState::Working => Self::Working,
            ActivityState::AwaitingPermission => Self::AwaitingPermission,
            ActivityState::AwaitingAnswer => Self::AwaitingAnswer,
        }
    }

    /// Glyph, colour and tooltip. Colours come from the live theme, so the
    /// chip reads as the same signal set every peer chip uses.
    fn appearance(self, cx: &App) -> (&'static str, gpui::Hsla, String) {
        let t = theme::current(cx);
        match self {
            Self::NotStarted => (
                metrics::ORCHESTRATOR_NOT_STARTED_GLYPH,
                t.orchestrator_not_started,
                s::orchestrator::not_started(),
            ),
            Self::Idle => (
                metrics::ORCHESTRATOR_IDLE_GLYPH,
                t.text_muted,
                s::orchestrator::idle(),
            ),
            Self::Working => (
                metrics::ORCHESTRATOR_WORKING_GLYPH,
                t.orchestrator_working,
                s::orchestrator::working(),
            ),
            Self::AwaitingPermission => (
                metrics::ORCHESTRATOR_PERMISSION_GLYPH,
                t.orchestrator_permission,
                s::orchestrator::awaiting_permission(),
            ),
            // The same "needs you" signal as a permission; only the words differ.
            Self::AwaitingAnswer => (
                metrics::ORCHESTRATOR_PERMISSION_GLYPH,
                t.orchestrator_permission,
                s::orchestrator::awaiting_answer(),
            ),
            Self::Failed => (
                metrics::ORCHESTRATOR_FAILED_GLYPH,
                t.orchestrator_failed,
                s::orchestrator::failed(),
            ),
        }
    }
}

pub(super) fn render(
    state: OrchestratorChipState,
    workspace: WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let (glyph, color, tooltip) = state.appearance(cx);
    button_status_pill_bare("status-orchestrator", cx)
        .flex_none()
        .text_size(px(theme::STATUS_BAR_FONT_SIZE))
        .tooltip(SharedString::from(tooltip))
        .child(
            div()
                .w(px(metrics::ORCHESTRATOR_GLYPH_WIDTH))
                .text_color(color)
                .child(glyph),
        )
        .child(SharedString::from(s::orchestrator::label()))
        // One dispatch; the body cannot be a `Workspace` method — see
        // `orchestrator::start_or_toggle_from_chip`.
        .on_click(move |_, window, cx| {
            crate::orchestrator::start_or_toggle_from_chip(&workspace, window, cx);
        })
        .into_any_element()
}

#[cfg(test)]
mod tests;
