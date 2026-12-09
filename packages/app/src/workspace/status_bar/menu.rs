//! Shared chrome for the status bar's chip popups: each opens above the bar
//! and reads header, separator, body, then — for menus — a footer action.
//! A popup taller than the room above the bar scrolls only its body.
//! Panels carry the menu's padding in their content, separators edge to edge.

use crate::ui::theme;
use crate::ui::{Button, Divider, DropdownMenu as _, Popover, PopupMenu, PopupMenuItem};
use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, Div, Hsla, IntoElement, SharedString, Window,
    div, prelude::*, px,
};

/// Every popup-bearing chip sits in the bar's right cluster at the window's
/// bottom edge, so popups grow up and left from the chip rather than being
/// pushed back over the bar by the window-edge snap.
pub(super) const ANCHOR: Anchor = Anchor::BottomRight;

/// The `PopupMenu` edge padding (`p_1`), reproduced inside panels; tracks
/// the vendored value.
const EDGE_PAD: f32 = theme::PAD_XS;
/// Where a menu item's text starts: the edge padding plus the item's own.
const ROW_INSET: f32 = EDGE_PAD + theme::PAD_STANDARD;
/// A panel's border, both sides; its padding lives in the content.
pub(super) const PANEL_CHROME: f32 = 2.0 * theme::INPUT_BORDER_WIDTH;
/// A scrolling panel body's left inset; its right side is the scrollbar's.
pub(super) const PANEL_BODY_INSET: f32 = ROW_INSET;
/// The vendored `Popover`'s gap between chip and popup (`bottom_1`) and its
/// window-edge snap margin; both track the vendor values.
const ANCHOR_GAP: f32 = theme::PAD_XS;
const SNAP_MARGIN: f32 = theme::PAD_STANDARD;

/// The tallest popup that fits between the window's top snap margin and the
/// bar; a taller panel runs off the top edge, a taller menu is snapped back
/// down over the bar.
fn room_above_bar(window: &Window) -> f32 {
    let viewport_h = f32::from(window.viewport_size().height);
    (viewport_h - super::STATUS_BAR_HEIGHT - ANCHOR_GAP - SNAP_MARGIN).max(0.0)
}

/// A chip's dropdown menu, opened above the chip. `shot_id` names it to the
/// screenshot harness, which opens it without a click.
pub(super) fn dropdown(
    shot_id: &'static str,
    trigger: Button,
    builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    cx: &App,
) -> AnyElement {
    // Past the room above the bar the menu scrolls rather than covering it;
    // a menu that fits has nothing to scroll and shows no scrollbar. The room
    // is re-read each render, so a resize under an open menu re-caps it.
    let builder = move |menu, window: &mut Window, cx: &mut Context<PopupMenu>| {
        builder(menu, window, cx)
            .max_h_in_window(|window| px((room_above_bar(window) - PANEL_CHROME).max(0.0)))
            .scrollable(true)
    };
    #[cfg(feature = "screenshot")]
    if super::screenshot::is_open(shot_id, cx) {
        return super::screenshot::open_menu(shot_id, trigger, builder);
    }
    #[cfg(not(feature = "screenshot"))]
    let _ = (shot_id, cx);
    trigger
        .dropdown_menu_with_anchor(ANCHOR, builder)
        .into_any_element()
}

/// A chip's browsing panel, opened above the chip. Its content carries the
/// padding: rows through [`panel_row`] / [`panel_body`].
pub(super) fn popover(id: &'static str, cx: &App) -> Popover {
    let popover = Popover::new(id).anchor(ANCHOR).p_0();
    #[cfg(feature = "screenshot")]
    let popover = super::screenshot::open_for_shot(popover, id, cx);
    #[cfg(not(feature = "screenshot"))]
    let _ = cx;
    popover
}

/// A panel's sized column: `content_width` wide inside the body inset and
/// chrome, its body at most `body_max` tall, the whole within the room above
/// the bar so a short window scrolls the body instead of covering the chip.
pub(super) fn panel(window: &Window, content_width: f32, body_max: f32) -> Div {
    let natural = body_max + theme::POPOVER_HEADER_BUDGET + PANEL_CHROME;
    crate::ui::popover_panel(
        window,
        crate::ui::PanelLimits {
            width: content_width + PANEL_BODY_INSET + PANEL_CHROME,
            max_height: natural.min(room_above_bar(window)),
            min_height: 0.0,
            margin: theme::POPOVER_WINDOW_MARGIN,
            chrome: PANEL_CHROME,
        },
        None,
    )
}

/// How a header's state reads. Resolved at render: a menu is built once per
/// open, and a theme swap must still repaint its header.
#[derive(Clone, Copy)]
pub(super) enum Tone {
    /// The header's own colour.
    Plain,
    /// A colour that does not follow the theme (usage severity).
    Fixed(Hsla),
    /// A theme slot that asks for attention.
    Themed(fn(&App) -> Hsla),
}

impl Tone {
    fn resolve(self, cx: &App) -> Option<Hsla> {
        match self {
            Self::Plain => None,
            Self::Fixed(color) => Some(color),
            Self::Themed(slot) => Some(slot(cx)),
        }
    }
}

/// Title left, state right; the state truncates before the title does.
fn header_line(
    title: SharedString,
    state: Option<SharedString>,
    state_tone: Tone,
    cx: &App,
) -> Div {
    let state_tone = state_tone.resolve(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(theme::GAP_LG))
        .text_size(px(theme::FONT_SIZE_SM))
        .child(div().flex_none().child(title))
        .children(state.map(|state| {
            div()
                .min_w_0()
                .truncate()
                .when_some(state_tone, |el, tone| el.text_color(tone))
                .child(state)
        }))
        .debug_selector(|| "status-menu-header".into())
}

/// Opens a menu with its header and separator, kept above the body when an
/// overflowing menu scrolls.
pub(super) fn with_header(
    menu: PopupMenu,
    title: impl Into<SharedString>,
    state: Option<SharedString>,
    state_tone: Tone,
) -> PopupMenu {
    menu.item(menu_header(title, state, state_tone))
        .separator()
        .pin_head()
}

/// A menu's header item: inert, at the shared menu width.
fn menu_header(
    title: impl Into<SharedString>,
    state: Option<SharedString>,
    state_tone: Tone,
) -> PopupMenuItem {
    let title = title.into();
    PopupMenuItem::element(move |_window, cx| {
        header_line(title.clone(), state.clone(), state_tone, cx)
            .w(px(theme::STATUS_BAR_MENU_WIDTH))
            .into_any_element()
    })
    .disabled(true)
}

/// The separator and the single footer action that close every menu, kept
/// below the body when an overflowing menu scrolls.
pub(super) fn with_footer(
    menu: PopupMenu,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> PopupMenu {
    menu.pin_foot()
        .separator()
        .item(PopupMenuItem::new(label.into()).on_click(on_click))
}

/// A panel's header row, padded like a menu's first item.
pub(super) fn panel_header(
    title: impl Into<SharedString>,
    state: Option<SharedString>,
    state_tone: Tone,
    cx: &App,
) -> AnyElement {
    let t = theme::current(cx);
    panel_row(
        header_line(title.into(), state, state_tone, cx)
            .w_full()
            .text_color(t.text_muted),
    )
    .pt(px(EDGE_PAD + theme::GAP_XS))
    .pb(px(theme::GAP_XS))
    .into_any_element()
}

/// A border-to-border separator, the panel twin of `PopupMenu::separator`.
pub(super) fn panel_separator() -> AnyElement {
    div()
        .flex_none()
        .child(Divider::horizontal())
        .into_any_element()
}

/// Wraps panel content in a menu item's horizontal inset.
pub(super) fn panel_row(child: impl IntoElement) -> Div {
    div().flex_none().px(px(ROW_INSET)).child(child)
}

/// A panel's scrolling body: the row inset on the left only, so the
/// scrollbar sits at the panel's edge. Takes the panel's remaining height.
pub(super) fn panel_body(child: impl IntoElement) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .pl(px(PANEL_BODY_INSET))
        .pb(px(EDGE_PAD))
        .child(child)
}

/// The leading column every body row reserves, so names align whether the
/// row carries a selection dot, an icon, or nothing.
fn gutter(mark: Option<AnyElement>) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .w(px(theme::CONTROL_ICON_SIZE))
        .children(mark)
}

fn selection_dot(cx: &App) -> AnyElement {
    div()
        .w(px(theme::STATUS_BAR_DOT_SIZE))
        .h(px(theme::STATUS_BAR_DOT_SIZE))
        .rounded_full()
        .bg(theme::current(cx).text_primary)
        .into_any_element()
}

/// One choice: the dot gutter, then its name over an optional muted,
/// wrapping description. The dot marks the current choice.
pub(super) fn choice_row(
    name: SharedString,
    description: Option<SharedString>,
    selected: bool,
    cx: &App,
) -> AnyElement {
    let t = theme::current(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .w(px(theme::STATUS_BAR_MENU_WIDTH))
        .py(px(theme::PAD_SM))
        .child(gutter(selected.then(|| selection_dot(cx))))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().child(name))
                .children(description.map(|description| {
                    div()
                        .text_size(px(theme::FONT_SIZE_SM))
                        .text_color(t.text_muted)
                        .child(description)
                })),
        )
        .into_any_element()
}

/// An action or note aligned with the choice names; `mark` (an agent icon,
/// a spinner) sits in the gutter.
pub(super) fn action_row(mark: Option<AnyElement>, label: SharedString) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .w(px(theme::STATUS_BAR_MENU_WIDTH))
        .child(gutter(mark))
        .child(div().flex_1().min_w_0().child(label))
        .into_any_element()
}

/// A muted group heading inside a menu body; `mark` sits in the gutter.
pub(super) fn section_row(mark: Option<AnyElement>, label: SharedString, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .w(px(theme::STATUS_BAR_MENU_WIDTH))
        .text_size(px(theme::FONT_SIZE_SM))
        .text_color(theme::current(cx).text_muted)
        .child(gutter(mark))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .into_any_element()
}

#[cfg(test)]
mod tests;
