//! The tool card's header: a tool-kind icon + short label leading, the
//! collapsed title summary stretching, and the background, exit and status
//! marks trailing.

use super::*;

impl<'a> ToolCardParts<'a> {
    /// A tool-kind icon + a short label — the agent's own tool name
    /// (Bash/Grep/…) when it surfaced one, else the fixed-vocabulary kind label
    /// (Read/Edit/Search/…). Either way it's a short identifier, never the long
    /// or multiline title, so the header line never grows — the full title is
    /// not a summary here, it moves to the expanded body instead. Collapsed, a
    /// dimmed one-line summary of the title fills the stretch slot before the
    /// badges so the card still reads at a glance without expanding.
    pub(super) fn header(&self, cx: &App) -> FoldHeader<'a> {
        let tc = self.tc;
        let mut header =
            FoldHeader::with_summary(|| Some(SummaryLine::plain(tool_title_summary(&tc.title))))
                .leading(self.header_leading(cx));
        if tc.is_background() {
            header = header.trailing(self.background_badge(cx));
        }
        // Pushed before the status mark so the status — always present — stays
        // the rightmost element and card-to-card right alignment doesn't shift.
        if let Some(exit_label) = exit_badge_label(&tc.exit) {
            header = header.trailing(self.exit_badge(exit_label));
        }
        header.trailing(self.status_mark(cx))
    }

    fn header_leading(&self, cx: &App) -> AnyElement {
        let Self {
            tc,
            ctx,
            fg,
            font_size,
            ..
        } = *self;
        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::GAP_SM))
            .child(Icon::empty().path(tool_icon(tc)).xsmall().text_color(fg))
            .child(
                div()
                    .flex_none()
                    .text_color(fg)
                    .text_size(font_size)
                    .child(SharedString::from(tool_header_label(tc))),
            )
            .children(command_tags(
                &tc.id,
                ctx.command_analysis.get(&tc.id),
                ctx.dim,
                cx,
            ))
            .into_any_element()
    }

    /// Detached shell command (`run_in_background: true`): the tool completes
    /// immediately with an ack while the real process keeps running, so a
    /// chip marks it as launched-in-background — otherwise the card is
    /// indistinguishable from a normal one-shot command.
    fn background_badge(&self, cx: &App) -> AnyElement {
        let dim = self.ctx.dim;
        daruda_ui::Badge::new(SharedString::from(s::agent_chat::tool_background()))
            .bg_color(theme::dim_toward_gray(theme::agent_chat_tint(cx), dim))
            .border_color(theme::dim_toward_gray(
                theme::agent_chat_border_tint(cx),
                dim,
            ))
            .text_color(theme::dim_toward_gray(theme::agent_chat_fg_muted(cx), dim))
            .into_any_element()
    }

    /// A shell command that exited abnormally (nonzero code or killed by a
    /// signal) gets its own badge ahead of the status one, so a collapsed
    /// "Failed" card still says *what kind* of failure it was.
    fn exit_badge(&self, exit_label: String) -> AnyElement {
        daruda_ui::Badge::new(SharedString::from(exit_label))
            .text_color(self.ctx.t.banner_error_text)
            .into_any_element()
    }

    /// The status reads as a mark from the shared vocabulary (`status_icon`), so
    /// a group bar's verdict and its cards' agree. A live call carries its age
    /// beside the mark — a number says "how long" as well as "still going" — and
    /// the localized word stays reachable as the mark's tooltip.
    ///
    /// A subagent parent (Task/Agent) whose flattened children keep running past
    /// its own completion must not read "done": the adapter marks the parent
    /// `Completed` when its SDK call returns, but the child tool calls stream in
    /// and run afterward (see `LiveSubagentUnits`). While any nested descendant
    /// is live the unit is still working, so the mark reads in-progress until
    /// the whole subtree settles.
    fn status_mark(&self, cx: &App) -> AnyElement {
        let Self { ix, tc, ctx, .. } = *self;
        let effective_status = effective_tool_status(tc, ctx.live_units);
        let status_word = tool_status_badge(effective_status);
        div()
            .id(("agent-chat-tool-status", ix))
            .flex_none()
            .child(status_icon_with_age(
                effective_status,
                ctx.tool_started_at
                    .get(&tc.id)
                    .map(std::time::Instant::elapsed),
                ctx.t,
                ctx.dim,
                cx,
            ))
            .tooltip(daruda_ui::tooltip::text(status_word))
            .into_any_element()
    }
}
