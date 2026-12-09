//! Shared list-page chrome; callers own scope, filtering and state transitions.

use gpui::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, IntoElement, SharedString, Window, div,
    prelude::*, px,
};

use super::{Button, ButtonVariants as _, InputState, button_bare, disclosure, theme};

pub fn header(
    title: impl Into<SharedString>,
    scope: impl IntoElement,
    action: impl IntoElement,
    close: impl IntoElement,
    cx: &App,
) -> Div {
    // Wraps rather than squeezing the actions to nothing in a narrow column,
    // such as the list beside a detail.
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(theme::GAP_STANDARD))
        .gap_y(px(theme::GAP_SM))
        .px(px(theme::DOCK_PAGE_PAD))
        .py(px(theme::PAD_STANDARD))
        .child(
            div()
                .flex_none()
                .text_size(px(theme::FONT_SIZE_MD))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::current(cx).text_primary)
                .child(title.into()),
        )
        .child(scope)
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(theme::GAP_STANDARD))
                .child(action)
                .child(close),
        )
}

pub fn toolbar() -> Div {
    div().flex().items_center().gap(px(theme::GAP_STANDARD))
}

pub fn search(
    clear_id: &'static str,
    clear_tooltip: SharedString,
    state: &Entity<InputState>,
    has_query: bool,
    on_clear: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    div()
        .flex()
        .w_full()
        .min_w_0()
        .child(crate::input::search_with_clear(
            clear_id,
            clear_tooltip,
            state,
            has_query,
            on_clear,
            cx,
        ))
}

pub fn results(message: impl Into<SharedString>, clear: Option<AnyElement>, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(theme::GAP_SM))
        .text_size(px(theme::FONT_SIZE_MD))
        .text_color(theme::current(cx).text_muted)
        .child(message.into())
        .children(clear)
}

pub fn group_header(
    id: impl Into<ElementId>,
    disclosure_id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    expanded: bool,
    cx: &App,
) -> Button {
    button_bare(id)
        .ghost()
        .tab_stop(true)
        .w_full()
        .justify_start()
        .text_color(theme::current(cx).text_muted)
        .child(disclosure(disclosure_id, expanded))
        .child(label.into())
}

pub fn empty(message: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(theme::GAP_STANDARD))
        .py(px(theme::DOCK_PAGE_PAD))
        .child(crate::empty_message(message, cx))
}

#[cfg(test)]
mod tests;
