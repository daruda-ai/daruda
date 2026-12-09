//! Saving a pane's own transcript choice as its agent's default.
//!
//! The host's [`AgentDefaultWriter`] lands it in `[[agents]]`, whose observers
//! reseed every pane still following that agent. The pane that saved stops
//! being an override: it keeps what is on screen, now as config's value.

use std::rc::Rc;

use daruda_config::{TAIL_WINDOW_DEFAULT, TranscriptDefault};
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use gpui::{App, Context};

use super::super::pane_choice::PaneChoice;
use super::super::rows::tail::StepWindow;
use super::AgentChatView;
use daruda_transcript::display_filter::DisplayFilter;
use daruda_transcript::fold_mode::FoldMode;

/// Writes `value` onto the catalog entry `agent_id` launches from. `Err`
/// says why it did not land, for the pane to report.
pub type AgentDefaultWriter = Rc<dyn Fn(&str, TranscriptDefault, &mut App) -> Result<(), String>>;

impl AgentChatView {
    /// Write this pane's fold matrix as its agent's default.
    pub(crate) fn save_fold_mode_as_agent_default(&mut self, cx: &mut Context<Self>) {
        let mode = self.fold.mode();
        if !self.write_agent_default(TranscriptDefault::FoldMode(fold_tokens(mode)), cx) {
            return;
        }
        self.defaults.fold_mode = mode;
        self.fold.follow_current_mode();
        self.after_agent_default_saved(cx);
    }

    /// Write this pane's visible set as its agent's default.
    pub(crate) fn save_display_filter_as_agent_default(&mut self, cx: &mut Context<Self>) {
        let filter = self.display_filter.value();
        if !self.write_agent_default(TranscriptDefault::DisplayFilter(filter_tokens(filter)), cx) {
            return;
        }
        self.defaults.filter = filter;
        self.display_filter = PaneChoice::Seeded(filter);
        self.after_agent_default_saved(cx);
    }

    /// Write both of this pane's activity windows as its agent's default.
    pub(crate) fn save_tail_window_as_agent_default(&mut self, cx: &mut Context<Self>) {
        let tail = StepWindow {
            steps: self.tail_steps.value(),
            calls: self.tail_calls.value(),
        };
        let value = TranscriptDefault::TailWindows {
            steps: window_size(tail.steps.size()),
            calls: window_size(tail.calls.size()),
        };
        if !self.write_agent_default(value, cx) {
            return;
        }
        self.defaults.tail = tail;
        self.tail_steps = PaneChoice::Seeded(tail.steps);
        self.tail_calls = PaneChoice::Seeded(tail.calls);
        self.after_agent_default_saved(cx);
    }

    /// The value on screen is unchanged, so nothing reprojects: only the
    /// follow state moved, which the bar's pin and the panel footer show.
    fn after_agent_default_saved(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.persist_pane_prefs(cx);
    }

    /// Persist `value` on the entry this pane's agent launches from. `false`
    /// leaves the pane as it was — still an override — and says why.
    fn write_agent_default(&self, value: TranscriptDefault, cx: &mut Context<Self>) -> bool {
        let writer = self.agent_default_writer.clone();
        match writer(&self.agent_id, value, cx) {
            Ok(()) => true,
            Err(detail) => {
                self.report_agent_default_failure(detail, cx);
                false
            }
        }
    }

    fn report_agent_default_failure(&self, detail: String, cx: &mut Context<Self>) {
        let report = ErrorReport::new("Saving the agent default failed")
            .severity(ErrorSeverity::Error)
            .message(detail)
            .with_context("agent", self.agent_id.clone())
            .at(file!(), line!())
            .dedup("agent_chat.save_agent_default")
            .build();
        cx.emit(super::AgentChatEvent::ReportError(report));
    }
}

/// The stored form of a fold matrix: nothing for the built-in.
fn fold_tokens(mode: FoldMode) -> Option<Vec<String>> {
    (mode != FoldMode::default()).then(|| mode.tokens())
}

/// The stored form of a visible set: nothing for the unfiltered default.
fn filter_tokens(filter: DisplayFilter) -> Option<Vec<String>> {
    (filter != DisplayFilter::default())
        .then(|| filter.tokens().into_iter().map(str::to_owned).collect())
}

/// The stored form of one window: nothing for the built-in size.
fn window_size(size: u8) -> Option<u8> {
    (size != TAIL_WINDOW_DEFAULT).then_some(size)
}

#[cfg(test)]
mod tests;
