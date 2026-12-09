//! The transcript-presentation defaults a chat pane starts on, as config
//! states them.

use daruda_config::{AgentConfig, AgentDefinition, TAIL_WINDOW_DEFAULT};

use super::rows::tail::{StepWindow, TailWindow};
use super::view::{ChatContentWidth, ToolSummaryStyle};
use daruda_transcript::display_filter::DisplayFilter;
use daruda_transcript::fold_mode::FoldMode;

/// What a chat pane's presentation starts on, as the resolved config states it.
/// One type because these are always derived together and always applied
/// together — at pane creation and again on every live config reload — so a
/// further setting cannot be added to one path and forgotten in the other.
///
/// The three transcript axes are stated per-agent, because what reads well
/// depends on what the agent emits: one agent produces no reasoning at all,
/// another produces it constantly. An axis the entry does not state falls
/// straight to the built-in value — there is no layer between the two.
/// `content_width` and `tool_summary` are the exceptions — see
/// [`ReaderDefaults`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TranscriptDefaults {
    pub(super) tail: StepWindow,
    pub(super) fold_mode: FoldMode,
    pub(super) filter: DisplayFilter,
    pub(super) content_width: ChatContentWidth,
    pub(super) tool_summary: ToolSummaryStyle,
}

/// The presentation axes config states once for every agent: how wide a
/// column reads and how terse a summary may be are properties of the reader,
/// not of what an agent emits. The Workspace holds the one mirror of these.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReaderDefaults {
    pub(crate) content_width: ChatContentWidth,
    pub(crate) tool_summary: ToolSummaryStyle,
}

impl ReaderDefaults {
    pub fn from_config(agent: &AgentConfig) -> Self {
        Self {
            content_width: ChatContentWidth::from_config(agent.use_reading_width),
            tool_summary: ToolSummaryStyle::from_config(agent.tool_summary_labels),
        }
    }
}

impl TranscriptDefaults {
    /// Resolve for the agent a pane runs under. `definition` is that agent's
    /// catalog entry, or `None` for an id no longer in the catalog — which
    /// resolves the same as an entry that states nothing of its own.
    /// `reader` is app-wide, so it arrives already resolved — the Workspace
    /// holds its one mirror, the way it holds `syntax_theme`.
    pub fn resolve(definition: Option<&AgentDefinition>, reader: ReaderDefaults) -> Self {
        let fold_tokens: &[String] = definition
            .and_then(|d| d.fold_mode.as_deref())
            .unwrap_or(&[]);
        let tail = StepWindow {
            steps: TailWindow::last(
                definition
                    .and_then(|d| d.tail_window)
                    .unwrap_or(TAIL_WINDOW_DEFAULT),
            ),
            calls: TailWindow::last(
                definition
                    .and_then(|d| d.tail_window_calls)
                    .unwrap_or(TAIL_WINDOW_DEFAULT),
            ),
        };
        // An empty list is a real visible set (nothing on screen), so only the
        // absent key falls through to the unfiltered default.
        let filter = definition.and_then(|d| d.display_filter.as_ref());
        Self {
            tail,
            content_width: reader.content_width,
            tool_summary: reader.tool_summary,
            fold_mode: FoldMode::from_tokens(fold_tokens.iter().map(String::as_str)),
            filter: filter.map_or_else(DisplayFilter::default, |tokens| {
                DisplayFilter::from_stored(tokens)
            }),
        }
    }
}

#[cfg(test)]
mod tests;
