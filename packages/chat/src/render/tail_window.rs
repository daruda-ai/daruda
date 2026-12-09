//! Activity-range tooltip and the shared range editor bound to this pane.

#[cfg(test)]
use daruda_config::TAIL_WINDOW_CHOICES;
use gpui::{AnyElement, Context};
use std::rc::Rc;

use super::axis_chip::axis_chip_label;
use crate::pane_choice::PaneChoice;
use crate::rows::tail::{TailLevel, TailWindow};
use crate::strings as s;
use crate::view::AgentChatView;
use daruda_store::project::PaneId;
use daruda_transcript::editor::range::{RangeLevel, range_editor};
use daruda_transcript::editor::{ResetSpec, SaveSpec};
use daruda_ui::theme;

/// Both levels' choices, as the chip and its two surfaces read them.
#[derive(Clone, Copy)]
pub(in crate::render) struct TailChoices {
    pub steps: PaneChoice<TailWindow>,
    pub calls: PaneChoice<TailWindow>,
}

impl TailChoices {
    /// Whether the whole axis still follows config — both levels do.
    pub(in crate::render) fn is_following(self) -> bool {
        self.steps.is_following() && self.calls.is_following()
    }
}

/// The chip's full text, overridden mark included. Also the tail axis's line in
/// the compact bar's tooltip, so the two readings cannot diverge.
///
/// The second slot appears only when the call level withholds something the
/// steps slot does not already state — not when it matches the steps, and not
/// on `All`, which withholds no call at all.
pub(super) fn tail_window_chip_label(tail: TailChoices) -> String {
    let steps = tail.steps.value();
    let calls = tail.calls.value();
    let value = if calls == TailWindow::All || calls == steps {
        tail_window_value(steps)
    } else {
        daruda_transcript::editor::range::pair_label(
            tail_window_value(steps),
            tail_window_value(calls),
        )
    };
    // The mark is about following config, and an axis is following only when
    // both of its levels are.
    axis_chip_label(s::agent_chat::tail_window_chip(&value), tail.is_following())
}

pub(super) fn tail_window_panel(
    view: &gpui::WeakEntity<AgentChatView>,
    current: TailChoices,
    pane_id: PaneId,
    cx: &mut Context<daruda_ui::PopoverState>,
) -> AnyElement {
    let change = view.clone();
    let reset = view.clone();
    let save_view = view.clone();
    range_editor(
        &format!("agent-chat-{pane_id}"),
        [current.steps.value().size(), current.calls.value().size()],
        theme::agent_chat_font_size(cx),
        Rc::new(move |level, size, _, app| {
            if let Some(view) = change.upgrade() {
                let level = match level {
                    RangeLevel::Steps => TailLevel::Steps,
                    RangeLevel::Calls => TailLevel::Calls,
                };
                view.update(app, |v, cx| {
                    v.set_tail_window(level, TailWindow::last(size), cx)
                });
            }
        }),
        Some(ResetSpec {
            label: s::agent_chat::use_agent_defaults(),
            source: super::fold_mode::pane_source(current.is_following()),
            save: Some(SaveSpec {
                label: s::agent_chat::save_as_agent_default(),
                on_save: Rc::new(move |_window, app| {
                    if let Some(view) = save_view.upgrade() {
                        view.update(app, |v, cx| v.save_tail_window_as_agent_default(cx));
                    }
                }),
            }),
            overridden: !current.is_following(),
            on_reset: Rc::new(move |_, app| {
                if let Some(view) = reset.upgrade() {
                    view.update(app, |v, cx| v.reset_tail_window(cx));
                }
            }),
        }),
        cx,
    )
}

/// The chip's value slot reuses the menu item's own wording, so the chip and
/// the item that set it read alike — and a bare count can't be mistaken for the
/// "N earlier steps" row it sits above.
fn tail_window_value(tail: TailWindow) -> String {
    match tail {
        TailWindow::All => daruda_transcript::editor::range::all_label(),
        TailWindow::Last(n) => daruda_transcript::editor::range::count_label(n),
    }
}

#[cfg(test)]
mod tests;
