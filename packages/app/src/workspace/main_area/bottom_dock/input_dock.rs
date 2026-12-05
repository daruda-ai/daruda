//! The bottom dock's shared input owned by [`crate::workspace::Workspace`]:
//! one `InputState` every input-capable pane types into, and the per-pane
//! drafts swapped through it on focus changes. Rendered by
//! [`super::terminal_input`].

use std::collections::HashMap;

use gpui::{AppContext, Context, Subscription, Window};

use crate::workspace::Workspace;
use crate::workspace::main_area::pane_tree::PaneId;

pub(in crate::workspace) struct InputDock {
    /// Multi-line text input bound to the built-in "Input" bottom panel.
    /// Sends typed text verbatim to the focused terminal pane on Cmd+Enter
    /// or the inline Submit button click. The send button and drop chrome
    /// live in [`super::terminal_input`] rather than wrapping the state in an
    /// `InputPanel` composite (the commit input still uses `InputPanel` for
    /// its dropdown + floating-bar layout).
    pub(in crate::workspace) input: gpui::Entity<crate::ui::TextareaState>,
    pub(in crate::workspace) font: daruda_config::font::InputFontConfig,
    /// Effective auto-grow limit after reserving dock chrome and strips.
    pub(in crate::workspace) row_limit: usize,
    /// Keeps the input's subscription alive with the Workspace.
    _subscription: Subscription,
    /// Displayed rows after applying the viewport budget. Text changes and
    /// visible frame preparation reconcile soft wrapping and strip changes.
    pub(in crate::workspace) line_count: usize,
    /// The user expanded the composer past `[agent] input_max_rows`; an
    /// emptied draft collapses it again.
    pub(in crate::workspace) expanded: bool,
    /// When true, the bottom dock shows the built-in "Input" panel instead
    /// of the active macro tab.
    pub(in crate::workspace) visible: bool,
    /// Per-pane unsent text and reference snapshots, swapped by recipient
    /// binding. Empty drafts and closed panes are removed rather than retained.
    drafts: HashMap<PaneId, crate::ui::InputContent>,
    /// The input-capable pane whose draft is currently visible in `input` —
    /// the last-focused or explicitly selected Terminal / AgentChat pane. Draft saves key off this
    /// rather than the outgoing `focused_pane_id`, so text typed while a
    /// non-input pane (File / TaskEdit) held focus still saves to the pane it
    /// was meant for on the next input-pane focus. `None` until the first
    /// input-capable pane is focused.
    owner: Option<PaneId>,
    /// What the host remembers about the question the composer answers.
    pub(in crate::workspace) question: super::question_binding_ops::QuestionMarks,
    /// The slash-command list open over the composer, recomputed on every
    /// edit; `None` when the cursor is not on a `/`-token or nothing matches.
    pub(in crate::workspace) slash: Option<SlashMenu>,
}

/// The open slash-command list and its highlighted row.
pub(in crate::workspace) struct SlashMenu {
    pub(in crate::workspace) matched: super::slash_command::SlashMatch,
    pub(in crate::workspace) selected: usize,
}

impl InputDock {
    /// The pane whose text the input shows now.
    pub(in crate::workspace) fn owner(&self) -> Option<PaneId> {
        self.owner
    }

    pub(in crate::workspace) fn is_owner(&self, pane: PaneId) -> bool {
        self.owner == Some(pane)
    }

    /// The input now shows `pane`'s text, or no pane's.
    pub(in crate::workspace) fn set_owner(&mut self, pane: Option<PaneId>) {
        self.owner = pane;
    }

    /// What `pane` typed and has not sent, kept while it is not the owner.
    pub(in crate::workspace) fn draft(&self, pane: PaneId) -> Option<&crate::ui::InputContent> {
        self.drafts.get(&pane)
    }

    /// The panes holding a draft.
    pub(in crate::workspace) fn draft_panes(&self) -> impl Iterator<Item = PaneId> + '_ {
        self.drafts.keys().copied()
    }

    /// Keep `content` as `pane`'s draft; an empty one is not kept.
    pub(in crate::workspace) fn keep_draft(
        &mut self,
        pane: PaneId,
        content: crate::ui::InputContent,
    ) {
        if content.text().is_empty() {
            self.drafts.remove(&pane);
        } else {
            self.drafts.insert(pane, content);
        }
    }

    pub(in crate::workspace) fn drop_draft(&mut self, pane: PaneId) {
        self.drafts.remove(&pane);
    }

    /// `pane` is gone: its draft goes, and the input no longer shows it.
    pub(in crate::workspace) fn forget(&mut self, pane: PaneId) {
        self.drafts.remove(&pane);
        if self.owner == Some(pane) {
            self.owner = None;
        }
    }

    /// Rows the composer may grow to: the configured cap, or the setting's
    /// ceiling while the user has expanded it.
    pub(in crate::workspace) fn requested_max_rows(&self, configured: u8) -> usize {
        if self.expanded {
            usize::from(daruda_config::agent::INPUT_MAX_ROWS_MAX)
        } else {
            usize::from(configured)
        }
    }

    /// Gives the composer the font it renders with, so a value shapes and
    /// counts its auto-grow rows before the composer is drawn. Without it a
    /// value set earlier waits for the first draw, and the dock height derived
    /// from those rows trails the text by a frame.
    pub(in crate::workspace) fn prepare_font(
        state: &mut crate::ui::TextareaState,
        font: &daruda_config::font::InputFontConfig,
        cx: &mut Context<crate::ui::TextareaState>,
    ) {
        state.set_font_metrics(gpui::font(font.family.clone()), gpui::px(font.size), cx);
    }

    pub(in crate::workspace) fn new(
        config: &daruda_config::Config,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let ws_for_text = cx.entity().downgrade();
        let terminal_input = cx.new(|cx_state| {
            let max_rows = usize::from(config.agent.input_max_rows);
            let mut state = crate::ui::TextareaState::new(window, cx_state)
                .auto_grow(1, max_rows)
                .on_empty_text_input(move |text, _, app| {
                    ws_for_text.upgrade().is_some_and(|ws| {
                        ws.update(app, |ws, cx| ws.question_text_shortcut(text, cx))
                    })
                });
            Self::prepare_font(&mut state, &config.font.input, cx_state);
            state.set_placeholder(
                crate::surface::strings::bottom_dock::input_placeholder(),
                window,
                cx_state,
            );
            state
        });
        // Composer actions run in capture phase; this subscription follows
        // text changes and handles submits emitted by the field itself.
        let terminal_input_sub = cx.subscribe_in(
            &terminal_input,
            window,
            |this, _, ev: &crate::ui::InputEvent, window, cx| match ev {
                crate::ui::InputEvent::PressEnter {
                    secondary: true, ..
                } => {
                    this.send_terminal_input(window, cx);
                }
                crate::ui::InputEvent::Change => {
                    this.refresh_slash_menu(cx);
                    this.collapse_composer_if_empty(window, cx);
                    this.adapt_dock_to_input_lines(window, cx);
                    // The composer no longer holds what the resume gesture was
                    // armed against, so the next Enter sends rather than confirms.
                    this.disarm_queue_resume(cx);
                    // The question's draft hint, held-back prompt and
                    // placeholder all follow the composer's text.
                    this.sync_question_composer(window, cx);
                }
                _ => {}
            },
        );
        Self {
            input: terminal_input,
            font: config.font.input.clone(),
            row_limit: usize::from(config.agent.input_max_rows),
            _subscription: terminal_input_sub,
            line_count: 1,
            expanded: false,
            visible: false,
            drafts: HashMap::new(),
            owner: None,
            question: Default::default(),
            slash: None,
        }
    }
}
