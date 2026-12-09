//! Tool-call cards (title + status badge + foldable body of diffs and output)
//! and the inline permission cards with their per-choice buttons.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use daruda_acp::CommandExit;
use daruda_acp::{ChatItem, ToolCallItem, ToolKindView, ToolOutputBlock, ToolStatusView};
use gpui::{
    AnyElement, App, ElementId, Hsla, IntoElement, MouseButton, Pixels, SharedString, Window, div,
    prelude::*, px,
};

use super::RenderAssets;
use super::diff::diff_block;
use super::embed::bounded_editor_embed;
use super::fold_header::{FoldHeader, FoldRow, SummaryLine, window_boundary_row};
use super::links::AgentChatMarkdownLinks;
use super::mermaid::{mermaid_code_block_render, mermaid_fence_element};
use super::status_icon::status_icon_with_age;
use super::tail_row::call_boundary_label;
use crate::agent_chat_helpers::{
    TurnBoundary, diff_editor_key, fold_context_at, renders_raw_input,
    renders_subagent_instructions, suppresses_live_subagent_output, tool_fold_key, tool_image_key,
};
use crate::fold::{FoldKey, FoldState};
use crate::output_editor::{output_editor_key, output_editor_source};
use crate::rows::subagent::{SubagentChildren, SubagentLens};
use crate::rows::tail::TailWindow;
use crate::rows::{FilterMatchIndex, LiveSubagentUnits, effective_tool_status};
use crate::strings as s;
use crate::view::AgentChatView;
use crate::view::questions::Questions;
use daruda_transcript::command_analysis::{CommandAnalysis, CommandAnalysisIndex, CommandEffect};
use daruda_transcript::tool_category::{ToolCategory, is_mcp_tool_name};
use daruda_ui::CachedImage;
use daruda_ui::theme;
use daruda_ui::{Icon, IconName, IconNamed as _, Sizable as _};

mod body;
mod header;
mod labels;
pub(super) mod output;
mod permission;
mod question;
use labels::{
    command_tags, exit_badge_label, tool_header_label, tool_status_badge, tool_title_summary,
};
pub(super) use labels::{name_keyed_icon, tool_icon, tool_kind_icon};
use output::{OutputBlockContext, output_block_view};
pub(super) use permission::permission_card;
pub(super) use question::question_form;
use question::{question_card, question_record};

/// Everything a card reads that does not change as it recurses into a
/// subagent's flattened children. Bundled because both call paths — the row
/// renderer and the recursion itself — otherwise restate the same long
/// argument list in the same order, which is the copy AGENTS.md's extraction rule
/// is about.
#[derive(Clone, Copy)]
pub(super) struct CardContext<'a> {
    pub(super) items: &'a [ChatItem],
    pub(super) live_units: &'a LiveSubagentUnits,
    pub(super) filter_matches: &'a FilterMatchIndex,
    pub(super) command_analysis: &'a CommandAnalysisIndex,
    pub(super) filter_revealed: bool,
    pub(super) boundary: TurnBoundary,
    pub(super) assets: RenderAssets<'a>,
    pub(super) fold: &'a FoldState,
    /// When each live call was first reported, so a card can show its age. Read
    /// by id rather than resolved per card: the map is the pane's, and a card
    /// cannot reach the view during render (Pitfall 5).
    pub(super) tool_started_at: &'a std::collections::HashMap<String, std::time::Instant>,
    /// The call level of the recent-steps axis, for a subagent card's own
    /// boundary among its children.
    pub(super) call_window: TailWindow,
    pub(super) t: &'a theme::DarudaTheme,
    pub(super) dim: f32,
    /// The host's external editor, named by the diff header's tooltip.
    pub(super) preferred_editor: &'a str,
    /// Questions the agent asked, drawn on the rows of the calls that asked.
    pub(super) questions: &'a Questions,
    /// The agent's name, for a question card's header.
    pub(super) agent_name: &'a str,
}

/// One card's own inputs, shared by its header (`header.rs`) and body
/// (`body.rs`) builders. `fg` and `font_size` are read once so the header's
/// label and the body's title share them.
#[derive(Clone, Copy)]
struct ToolCardParts<'a> {
    ix: usize,
    tc: &'a ToolCallItem,
    /// Subagent nesting level; the body's children render at `depth + 1`.
    depth: usize,
    ctx: CardContext<'a>,
    fg: Hsla,
    font_size: Pixels,
}

impl CardContext<'_> {
    fn fold_context(&self, key: &FoldKey, ix: usize) -> crate::fold::FoldContext {
        fold_context_at(key, ix, self.items, self.boundary, self.live_units)
    }
}

/// Tool invocation card — foldable (default collapsed once done, expanded while
/// in progress). The header leads with a fixed-width label (the agent's own tool
/// name, else the kind) so it never grows with a long or multiline title, keeps
/// the status badge right-anchored in the trailing slot, and — collapsed — fills
/// the stretch slot between them with a dimmed one-line summary of the title. The
/// body — full untruncated title, then diffs + plain-text output — shows only
/// when expanded; the card's border / bg chrome wraps the fold assembly either
/// way. The nested diffs are independently foldable.
pub(super) fn tool_card(
    ix: usize,
    tc: &ToolCallItem,
    depth: usize,
    ctx: CardContext<'_>,
    window: &mut Window,
    cx: &mut Context<AgentChatView>,
) -> AnyElement {
    // Derived here rather than by each caller: a subagent launch takes
    // `FoldKey::Subagent` and every other call takes `FoldKey::Tool`, and a
    // caller that got that pair wrong would give the card a key its own toggle
    // never reads. Both call paths used to restate this.
    let key = tool_fold_key(tc);
    // A card holding a pending question below it stays open: the question has
    // no other row to be answered from.
    let expanded =
        ctx.fold.is_expanded(&key, ctx.fold_context(&key, ix)) || ctx.filter_matches.pins(&tc.id);
    if let Some(card) = question_in_place(tc, &key, expanded, ctx, cx) {
        return card;
    }
    let markdown_links = AgentChatMarkdownLinks::new(cx.weak_entity());
    let parts = ToolCardParts {
        ix,
        tc,
        depth,
        ctx,
        fg: theme::dim_toward_gray(theme::agent_chat_fg(cx), ctx.dim),
        font_size: px(theme::agent_chat_font_size(cx)),
    };
    let header = parts.header(cx);
    // Built inside `FoldRow::card`'s closure, so a collapsed card never pays
    // for it.
    let body = move |cx: &mut Context<AgentChatView>| parts.body(markdown_links, window, cx);
    let block = FoldRow::card(
        SharedString::from(format!("agent-chat-tool-{}", tc.id)),
        key,
        expanded,
        header,
        body,
    )
    .toggle_on_chevron()
    .render(ctx.dim, cx);
    card_frame(tc, block, ctx.dim, cx)
}

/// A question is the body of the call that asked it: its open form, or once
/// settled the record in the call's place. `None` for every other call.
fn question_in_place(
    tc: &ToolCallItem,
    key: &FoldKey,
    expanded: bool,
    ctx: CardContext<'_>,
    cx: &mut Context<AgentChatView>,
) -> Option<AnyElement> {
    let CardContext {
        questions,
        agent_name,
        dim,
        ..
    } = ctx;
    if let Some(open) = questions.open_for_tool(&tc.id) {
        let surface = theme::PaneSurfaceTokens::agent_chat(cx).dimmed(dim);
        let may_write = questions.first().map(|q| q.id) == Some(open.id);
        return Some(question_card(
            tc, open, may_write, agent_name, dim, &surface, cx,
        ));
    }
    let record = questions.record_for_tool(&tc.id)?;
    let surface = theme::PaneSurfaceTokens::agent_chat(cx).dimmed(dim);
    Some(question_record(
        tc,
        record,
        key.clone(),
        expanded,
        &surface,
        dim,
        cx,
    ))
}

/// The card's border / bg chrome around the fold assembly, error-toned for a
/// failed call.
fn card_frame(tc: &ToolCallItem, block: AnyElement, dim: f32, cx: &App) -> AnyElement {
    let tone = if matches!(tc.status, ToolStatusView::Failed) {
        super::card_frame::CardTone::Error
    } else {
        super::card_frame::CardTone::Standard
    };
    super::card_frame::CardFrame::new(tone)
        .render(dim, cx)
        .child(block)
        .into_any_element()
}

#[cfg(test)]
mod tests;
