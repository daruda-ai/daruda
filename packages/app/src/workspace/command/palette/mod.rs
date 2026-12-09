//! Command palette — Cmd+Shift+P fuzzy action search overlay.
//!
//! Renders a centered input box at the top of the workspace. Typing
//! narrows the action list by subsequence match; Enter executes the
//! focused action; Escape closes. Query and selection live in the shared
//! [`PickerState`]; the row chrome is [`crate::ui::picker_row`]; the
//! command table itself is [`entries`].
//!
//! Matching is smart-case, via `crate::fuzzy::fuzzy_match`: a lowercase
//! query is case-insensitive, but a single uppercase letter makes the
//! whole query case-sensitive against the Title-Case labels.

pub(super) mod entries;

/// Re-exported so the command table keeps the path the 4-point chain rule
/// names (`command::palette::PALETTE_ENTRIES`, `packages/app/src/AGENTS.md`).
pub(in crate::workspace) use entries::PALETTE_ENTRIES;

use super::picker::PickerState;
use crate::{surface::strings as s, ui::theme};
use gpui::{
    App, IntoElement, MouseButton, MouseDownEvent, RenderOnce, SharedString, Window, div,
    prelude::*, px,
};
use std::rc::Rc;

/// Every entry's label resolved, paired with its `PALETTE_ENTRIES`
/// index, sorted by the lowercased label.
///
/// The palette's one ordering decision, and the reason it cannot be
/// baked into `PALETTE_ENTRIES`: `label` is an i18n function, so the
/// order the reader sees exists only once the labels are resolved.
/// Lowercased `str::cmp` makes English case-insensitive and leaves
/// Hangul syllables in 가나다 order — no collation dependency.
///
/// Handing this pre-sorted slice to the matcher is also what makes
/// alphabetical the tiebreak: `fuzzy_match` keeps the input order for
/// equal scores, and an empty query scores everything equally.
fn sorted_labels() -> Vec<(usize, String)> {
    let mut labels: Vec<(usize, String)> = PALETTE_ENTRIES
        .iter()
        .enumerate()
        .map(|(i, entry)| (i, (entry.label)()))
        .collect();
    labels.sort_by_cached_key(|(_, label)| label.to_lowercase());
    labels
}

/// State for the command palette overlay. `is_open` stays here rather
/// than in [`PickerState`] — it is this view's own modal flag.
#[derive(Default, Clone)]
pub(in crate::workspace) struct CommandPaletteState {
    pub is_open: bool,
    pub picker: PickerState,
}

impl CommandPaletteState {
    pub fn open(&mut self) {
        self.is_open = true;
        self.picker.reset();
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.picker.reset();
    }

    /// `PALETTE_ENTRIES` indices for the rows actually drawn, best match
    /// first, alphabetical among equal scores.
    ///
    /// The single index space of the palette: the render path draws this
    /// in order and [`Self::focused_action_id`] indexes the same vector,
    /// so the highlighted row and the action Enter runs cannot drift
    /// apart. Any second, independently-sorted candidate list here would
    /// be exactly that bug.
    pub fn visible(&self) -> Vec<usize> {
        let sorted = sorted_labels();
        let labels: Vec<&str> = sorted.iter().map(|(_, label)| label.as_str()).collect();
        self.picker
            .visible(&labels)
            .into_iter()
            .map(|i| sorted[i].0)
            .collect()
    }

    /// Get the action id of the currently focused entry, if any.
    pub fn focused_action_id(&self) -> Option<&'static str> {
        self.visible()
            .get(self.picker.focused_index())
            .map(|&i| PALETTE_ENTRIES[i].id)
    }
}

/// GPUI render-once wrapper for the command palette floating overlay.
/// Renders an empty invisible div when the palette is closed.
#[derive(IntoElement)]
pub(in crate::workspace) struct CommandPaletteOverlay {
    pub(super) state: CommandPaletteState,
    #[allow(clippy::type_complexity)]
    pub(super) on_close: Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>,
    /// Activate the row at this visible index. `Rc` because every row needs
    /// its own handle to it.
    #[allow(clippy::type_complexity)]
    pub(super) on_pick: Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>,
}

impl CommandPaletteOverlay {
    pub(in crate::workspace) fn new(
        state: CommandPaletteState,
        on_close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        on_pick: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            state,
            on_close: Box::new(on_close),
            on_pick: Rc::new(on_pick),
        }
    }
}

/// Full-screen absolute overlay — click-to-dismiss hit target for the
/// command palette.
fn backdrop() -> gpui::Div {
    div().absolute().size_full().top_0().left_0()
}

impl RenderOnce for CommandPaletteOverlay {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.state.is_open {
            return div().into_any_element();
        }
        let state = self.state;
        let on_close = self.on_close;
        let visible = state.visible();

        let t = theme::current(cx);
        let input_border = t.border;
        let query_text = t.text_primary;
        let shortcut_text = t.text_subtle;
        let panel_bg = t.palette_bg;
        let panel_border = t.border;

        let input = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .px(px(theme::PALETTE_INPUT_PAD_X))
            .py(px(theme::PALETTE_INPUT_PAD_Y))
            .border_b_1()
            .border_color(input_border)
            .child(
                div()
                    .text_size(px(theme::PALETTE_QUERY_FONT_SIZE))
                    .text_color(query_text)
                    .child(if state.picker.query().is_empty() {
                        SharedString::from(s::command::type_command_placeholder())
                    } else {
                        SharedString::from(state.picker.query().to_string())
                    }),
            );

        let entries = div()
            .flex()
            .flex_col()
            .max_h(px(theme::PALETTE_MAX_HEIGHT))
            .overflow_hidden()
            .children(visible.iter().enumerate().map(|(vis_idx, &entry_idx)| {
                let entry = &PALETTE_ENTRIES[entry_idx];
                let shortcut = (!entry.shortcut.is_empty()).then(|| {
                    div()
                        .text_size(px(theme::PALETTE_SHORTCUT_FONT_SIZE))
                        .text_color(shortcut_text)
                        .child(crate::surface::shortcut_display::display(entry.shortcut))
                        .into_any_element()
                });
                let on_pick = self.on_pick.clone();
                crate::ui::picker_row(
                    vis_idx == state.picker.focused_index(),
                    SharedString::from((entry.label)()),
                    shortcut,
                    move |window, cx| on_pick(&vis_idx, window, cx),
                    cx,
                )
            }));

        let no_results = visible
            .is_empty()
            .then(|| crate::ui::picker_empty(s::command::no_matching_commands().into(), cx));

        let panel = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .mx_auto()
            .mt(px(theme::PALETTE_TOP_OFFSET))
            .w(px(theme::PALETTE_WIDTH))
            .bg(panel_bg)
            .border_1()
            .border_color(panel_border)
            .rounded(px(theme::PALETTE_RADIUS))
            .shadow_lg()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
            })
            .child(input)
            .child(entries)
            .when_some(no_results, |el, nr| el.child(nr));

        backdrop()
            .on_mouse_down(MouseButton::Left, on_close)
            .child(panel)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
