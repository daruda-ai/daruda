//! The tool card's expanded body, top to bottom: the full title, the raw-input
//! disclosure, a subagent's instructions, nested diffs, plain-text output, and
//! a subagent's flattened child calls.

use gpui::Div;

use super::*;

impl ToolCardParts<'_> {
    /// The full, untruncated title first (dropped from the header, so it needs
    /// a home — un-muted `fg` so it reads as the primary statement ahead of the
    /// muted raw-input/output labels and the diff blocks' own hunk-bg chrome
    /// below it), then an optional raw-input disclosure (generic tools), then
    /// nested diffs (each independently foldable), then plain-text output.
    pub(super) fn body(
        self,
        links: AgentChatMarkdownLinks,
        window: &mut Window,
        cx: &mut Context<AgentChatView>,
    ) -> AnyElement {
        let tc = self.tc;
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(theme::AGENT_CHAT_MSG_GAP))
            .child(self.full_title());
        if renders_raw_input(tc)
            && let Some(raw) = &tc.raw_input
        {
            body = body.child(self.raw_input_fold(raw, cx));
        }
        if renders_subagent_instructions(tc)
            && let Some(prompt) = tc.subagent_prompt()
        {
            if let Some(meta) = self.subagent_meta_chips(cx) {
                body = body.child(meta);
            }
            body = body.child(self.subagent_instructions(prompt, links.clone(), cx));
        }
        body = body.children(self.diffs(window, cx));
        if !tc.output.is_empty() && !suppresses_live_subagent_output(tc) {
            body = body.children(self.output(links, cx));
        }
        body = body.children(self.subagent_children(window, cx));
        body.into_any_element()
    }

    fn full_title(&self) -> Div {
        let Self {
            tc, fg, font_size, ..
        } = *self;
        div().text_color(fg).text_size(font_size).child(
            daruda_ui::selectable_text(
                SharedString::from(format!("agent-chat-tool-title-{}", tc.id)),
                SharedString::from(tc.title.clone()),
            )
            .color(fg)
            .text_size(font_size),
        )
    }

    /// Collapsed-by-default disclosure so the detail is on tap without
    /// cluttering the card. `FoldRow::block` builds its body only when
    /// expanded, so the pretty-print of a large `raw_input` blob stays off the
    /// render hot path (GPUI has no partial redraw) with no manual gate.
    fn raw_input_fold(
        &self,
        raw: &serde_json::Value,
        cx: &mut Context<AgentChatView>,
    ) -> AnyElement {
        let Self {
            ix,
            tc,
            ctx,
            font_size,
            ..
        } = *self;
        let dim = ctx.dim;
        let raw_key = FoldKey::ToolRawInput(tc.id.clone());
        let raw_expanded = ctx
            .fold
            .is_expanded(&raw_key, ctx.fold_context(&raw_key, ix));
        let raw_header = FoldHeader::bare().leading(
            div()
                .flex_none()
                .text_color(theme::dim_toward_gray(theme::agent_chat_fg_muted(cx), dim))
                .text_size(font_size)
                .child(SharedString::from(s::agent_chat::raw_input_label()))
                .into_any_element(),
        );
        FoldRow::block(
            SharedString::from(format!("agent-chat-rawin-{}", tc.id)),
            raw_key,
            raw_expanded,
            raw_header,
            |cx| {
                let pretty = serde_json::to_string_pretty(raw).unwrap_or_else(|_| raw.to_string());
                div()
                    .min_w_0()
                    .font_family(theme::FONT_FAMILY_MONOSPACE)
                    .text_color(theme::dim_toward_gray(theme::agent_chat_fg_subtle(cx), dim))
                    .text_size(font_size)
                    .child(
                        daruda_ui::selectable_text(
                            SharedString::from(format!("agent-chat-tool-rawin-{}", tc.id)),
                            SharedString::from(pretty),
                        )
                        .text_size(font_size),
                    )
                    .into_any_element()
            },
        )
        .toggle_on_chevron()
        .render(dim, cx)
    }

    /// The `Type: <kind>` and background chips above a subagent's
    /// instructions; `None` when the launch carries neither.
    fn subagent_meta_chips(&self, cx: &App) -> Option<Div> {
        let Self { tc, ctx, .. } = *self;
        let dim = ctx.dim;
        let chip_bg = theme::dim_toward_gray(theme::agent_chat_tint(cx), dim);
        let chip_border = theme::dim_toward_gray(theme::agent_chat_border_tint(cx), dim);
        let chip_fg = theme::dim_toward_gray(theme::agent_chat_fg_muted(cx), dim);
        let mut meta = div().flex().flex_row().flex_wrap().gap(px(theme::GAP_SM));
        let mut has_meta = false;
        if let Some(kind) = tc.subagent_type() {
            has_meta = true;
            meta = meta.child(
                daruda_ui::Badge::new(SharedString::from(s::agent_chat::subagent_type_chip(kind)))
                    .bg_color(chip_bg)
                    .border_color(chip_border)
                    .text_color(chip_fg)
                    .into_any_element(),
            );
        }
        if tc.subagent_run_in_background() == Some(true) {
            has_meta = true;
            meta = meta.child(
                daruda_ui::Badge::new(SharedString::from(s::agent_chat::tool_background()))
                    .bg_color(chip_bg)
                    .border_color(chip_border)
                    .text_color(chip_fg)
                    .into_any_element(),
            );
        }
        has_meta.then_some(meta)
    }

    /// Always on, not tucked behind a fold: the prompt is the spec the
    /// subagent's work is judged against, so it reads better as plain markdown
    /// prose sitting in the card the same way `Output` does below, rather than
    /// as one more disclosure to click open. Unlike `output`, which a
    /// completion event overwrites with the subagent's own result summary,
    /// `raw_input` (and so `prompt`) survives for the card's whole lifetime.
    /// Kept out of the generic raw-input JSON dump (`renders_raw_input`
    /// excludes this case) so it reads as prose, not technical args sharing a
    /// section with `subagent_type`/`run_in_background`. No section label: the
    /// `Type: <kind>` chip already marks this as a subagent, and the prompt
    /// text itself reads as instructions without a header announcing it.
    ///
    /// Same mermaid hook the assistant-prose body uses (`blocks.rs`), no
    /// bare-fence unwrap layered on: that unwrap exists only to undo Claude's
    /// `content`-channel markdownEscape wrapping (see `output_block_view`'s
    /// `Text` branch), and `prompt` — sourced from `raw_input`, never that
    /// channel — was never wrapped that way. A fence the prompt genuinely
    /// contains (a code example in the instructions) is real code, so it keeps
    /// the default boxed/highlighted rendering.
    fn subagent_instructions(
        &self,
        prompt: &str,
        links: AgentChatMarkdownLinks,
        cx: &App,
    ) -> daruda_ui::Markdown {
        let Self { tc, ctx, .. } = *self;
        let CardContext { assets, dim, .. } = ctx;
        super::super::blocks::pane_markdown(
            SharedString::from(format!("agent-chat-subagent-instructions-{}", tc.id)),
            SharedString::from(prompt.to_string()),
            theme::dim_toward_gray(theme::agent_chat_fg(cx), dim),
            assets.markdown_states,
            assets.image_cwd,
            cx,
        )
        .code_block_render(mermaid_code_block_render(assets.mermaid_images, dim))
        .link_click_handler(links.handler())
    }

    /// Each diff, independently foldable.
    fn diffs(&self, window: &mut Window, cx: &mut Context<AgentChatView>) -> Vec<AnyElement> {
        let Self { ix, tc, ctx, .. } = *self;
        let mut out = Vec::with_capacity(tc.diffs.len());
        for (di, diff) in tc.diffs.iter().enumerate() {
            let diff_key = diff_editor_key(&tc.id, di);
            let editor = ctx.assets.diff_editors.get(&diff_key);
            let diff_context = ctx.fold_context(&FoldKey::Diff(diff_key), ix);
            out.push(diff_block(
                &tc.id,
                di,
                diff,
                editor,
                ctx.assets.diff_stats,
                ctx.fold,
                diff_context,
                ctx.t,
                ctx.dim,
                ctx.preferred_editor,
                window,
                cx,
            ));
        }
        out
    }

    /// The muted `Output` label, then each output block.
    fn output(&self, links: AgentChatMarkdownLinks, cx: &App) -> Vec<AnyElement> {
        let Self { tc, ctx, .. } = *self;
        let mut out = Vec::with_capacity(tc.output.len() + 1);
        out.push(
            div()
                .text_color(theme::dim_toward_gray(
                    theme::agent_chat_fg_muted(cx),
                    ctx.dim,
                ))
                .text_size(px(theme::agent_chat_font_size(cx)))
                .child(SharedString::from(s::agent_chat::tool_output_label()))
                .into_any_element(),
        );
        let output_context = OutputBlockContext {
            assets: ctx.assets,
            t: ctx.t,
            dim: ctx.dim,
            links,
        };
        for (ix, block) in tc.output.iter().enumerate() {
            out.push(output_block_view(
                &tc.id,
                ix,
                block,
                output_context.clone(),
                cx,
            ));
        }
        out
    }

    /// Subagent activity: the Claude adapter flattens a spawned subagent's
    /// inner tool calls into this session, linking each to this Task/Agent call
    /// only via `parent_tool_id`. `rows::project` skips those children in the
    /// main flow; render them nested here (recursively — a child may itself
    /// spawn one) so the subagent reads as one unit that folds with its parent
    /// card.
    ///
    /// Which of them the card shows — the filter's admission, the step window,
    /// the live escape and the nesting cap together — is decided by
    /// `SubagentChildren`, so this only iterates the answer. Empty when none
    /// is shown, label included.
    fn subagent_children(
        &self,
        window: &mut Window,
        cx: &mut Context<AgentChatView>,
    ) -> Vec<AnyElement> {
        let Self {
            ix, tc, depth, ctx, ..
        } = *self;
        let dim = ctx.dim;
        let tail_key = FoldKey::SubagentTail(tc.id.clone());
        let tail_revealed = ctx
            .fold
            .is_expanded(&tail_key, ctx.fold_context(&tail_key, ix));
        let children = SubagentChildren::of(
            ctx.items,
            tc.id.as_str(),
            depth,
            SubagentLens {
                filter: ctx.filter_matches,
                filter_revealed: ctx.filter_revealed,
                live_units: ctx.live_units,
                calls: ctx.call_window,
                revealed: tail_revealed,
            },
        );
        if children.shown.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(children.shown.len() + 2);
        // Name the spawned subagent when the Task input carries its type
        // (`subagent_type`); fall back to the generic label otherwise.
        let subagent_label = match tc.subagent_type() {
            Some(kind) => s::agent_chat::subagent_label_typed(kind),
            None => s::agent_chat::subagent_label(),
        };
        out.push(
            div()
                .text_color(theme::dim_toward_gray(theme::agent_chat_fg_muted(cx), dim))
                .text_size(px(theme::agent_chat_font_size(cx)))
                .child(SharedString::from(subagent_label))
                .into_any_element(),
        );
        // The card's own step-axis boundary. These children own no row, so it
        // renders here rather than in the list — the same place the raw-input
        // disclosure lives.
        if children.offers_reveal() {
            out.push(window_boundary_row(
                SharedString::from(format!("agent-chat-subagent-tail-{}", tc.id)),
                tail_key,
                tail_revealed,
                SharedString::from(call_boundary_label(
                    children.hidden,
                    children.kept,
                    !tail_revealed,
                )),
                dim,
                cx,
            ));
        }
        for child in children.shown {
            // A nested child may itself be a subagent launch (a subagent that
            // spawns its own subagent); `tool_card` keys it the same way as a
            // top-level card, so it is collapsed by default when it is one.
            out.push(tool_card(child.ix, child.call, depth + 1, ctx, window, cx));
        }
        out
    }
}
