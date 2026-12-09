use super::*;
use gpui::{
    Bounds, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext,
    point, size,
};
use std::cell::Cell;
use std::rc::Rc;

/// What the probe chip opens.
#[derive(Clone, Copy)]
enum Popup {
    Menu,
    /// A menu with far more rows than any window shows, like a long
    /// account list.
    LongMenu,
    Panel,
    /// A panel whose body holds far more rows than any window shows.
    TallPanel,
}

/// A chip in a bar-high strip at the window's bottom-right corner, the way
/// the bar places it.
struct CornerProbe {
    popup: Popup,
    /// The chip's last hover report; a popup covering the chip occludes it.
    chip_hovered: Rc<Cell<bool>>,
    /// The menu item a click last activated.
    clicked: Rc<Cell<Option<&'static str>>>,
}

/// A body row at the shared menu width; only the first carries the
/// selector and reports its click.
fn probe_row(ix: usize, clicked: &Rc<Cell<Option<&'static str>>>) -> PopupMenuItem {
    let clicked = clicked.clone();
    PopupMenuItem::element(move |_window, _cx| {
        div()
            .w(px(theme::STATUS_BAR_MENU_WIDTH))
            .child(format!("row {ix}"))
            .when(ix == 0, |row| row.debug_selector(|| "probe-row-0".into()))
            .into_any_element()
    })
    .on_click(move |_, _, _| {
        if ix == 0 {
            clicked.set(Some("row 0"));
        }
    })
}

impl gpui::Render for CornerProbe {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chip_hovered = self.chip_hovered.clone();
        let clicked = self.clicked.clone();
        let trigger = crate::ui::button_status_pill_bare("probe-chip", cx)
            .child("chip")
            .on_hover(move |hovered, _, _| chip_hovered.set(*hovered))
            .debug_selector(|| "probe-chip".into());
        let popup = match self.popup {
            Popup::Menu => dropdown(
                "probe-menu",
                trigger,
                crate::ui::menu_builder({
                    let clicked = clicked.clone();
                    move |menu, _window, _cx| {
                        let menu = with_header(menu, "Title", Some("State".into()), Tone::Plain);
                        with_footer(menu.item(probe_row(0, &clicked)), "Footer", |_, _, _| {})
                    }
                }),
                cx,
            ),
            Popup::LongMenu => dropdown(
                "probe-long-menu",
                trigger,
                crate::ui::menu_builder(move |menu, _window, _cx| {
                    let menu = with_header(menu, "Title", None, Tone::Plain);
                    let menu = (0..40).fold(menu, |menu, ix| menu.item(probe_row(ix, &clicked)));
                    let clicked = clicked.clone();
                    with_footer(menu, "Footer", move |_, _, _| clicked.set(Some("footer")))
                }),
                cx,
            ),
            Popup::Panel => popover("probe-panel", cx)
                .trigger(trigger)
                .content(|_, _window, cx| {
                    panel_header("Title", Some("State".into()), Tone::Plain, cx)
                })
                .into_any_element(),
            Popup::TallPanel => popover("probe-tall-panel", cx)
                .trigger(trigger)
                .content(|_, window, cx| {
                    let rows = div()
                        .flex()
                        .flex_col()
                        .children((0..80).map(|ix| panel_row(format!("row {ix}"))));
                    panel(window, 200.0, 360.0)
                        .debug_selector(|| "probe-popup".into())
                        .child(panel_header("Title", None, Tone::Plain, cx))
                        .child(panel_separator())
                        .child(panel_body(
                            crate::ui::scroll_area("probe-scroll", px(360.0), rows)
                                .fill()
                                .max_h(px(360.0)),
                        ))
                })
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            .items_end()
            .child(
                div()
                    .h(px(super::super::STATUS_BAR_HEIGHT))
                    .flex()
                    .items_center()
                    .child(popup),
            )
    }
}

fn open_at_corner(
    cx: &mut TestAppContext,
    popup: Popup,
    window_h: f32,
) -> (Bounds<gpui::Pixels>, VisualTestContext) {
    crate::test_support::init_gpui_component(cx);
    let opts = gpui::WindowOptions {
        window_bounds: Some(gpui::WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(800.), px(window_h)),
        ))),
        ..Default::default()
    };
    let chip_hovered = Rc::default();
    let window = cx
        .update(|cx| {
            cx.open_window(opts, |_, cx| {
                cx.new(|_| CornerProbe {
                    popup,
                    chip_hovered,
                    clicked: Rc::default(),
                })
            })
        })
        .unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();
    let chip = vcx.debug_bounds("probe-chip").expect("chip painted");
    vcx.simulate_click(chip.center(), Modifiers::none());
    vcx.run_until_parked();
    (chip, vcx)
}

/// Whether the pointer reaches the chip at `chip`'s centre, or an open
/// popup occludes it.
fn chip_reachable(vcx: &mut VisualTestContext, chip: Bounds<gpui::Pixels>) -> bool {
    let hovered = vcx.update(|window, cx| {
        let probe = window.root::<CornerProbe>().flatten().expect("probe root");
        probe.read(cx).chip_hovered.clone()
    });
    vcx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
    vcx.simulate_mouse_move(chip.center(), None, Modifiers::none());
    vcx.run_until_parked();
    hovered.get()
}

/// A menu at the bottom edge opens upward instead of being snapped back
/// over the chip that opened it.
#[gpui::test]
fn a_menu_opens_above_its_chip(cx: &mut TestAppContext) {
    let (chip, mut vcx) = open_at_corner(cx, Popup::Menu, 600.0);
    let header = vcx.debug_bounds("status-menu-header").expect("opened");
    assert!(header.bottom() <= chip.top(), "{header:?} covers {chip:?}");
}

#[gpui::test]
fn a_panel_opens_above_its_chip(cx: &mut TestAppContext) {
    let (chip, mut vcx) = open_at_corner(cx, Popup::Panel, 600.0);
    let header = vcx.debug_bounds("status-menu-header").expect("opened");
    assert!(header.bottom() <= chip.top(), "{header:?} covers {chip:?}");
}

/// A full panel is taller than the room above the bar in a short window;
/// it scrolls its body and keeps clear of both the chip and the top edge.
#[gpui::test]
fn a_tall_panel_stays_above_its_chip_in_a_short_window(cx: &mut TestAppContext) {
    let (chip, mut vcx) = open_at_corner(cx, Popup::TallPanel, 400.0);
    let popup = vcx.debug_bounds("probe-popup").expect("opened");
    assert!(popup.bottom() <= chip.top(), "{popup:?} covers {chip:?}");
    assert!(
        popup.top() >= px(SNAP_MARGIN),
        "{popup:?} runs into the window's top edge"
    );
}

/// Wheels the menu down over its first body row.
fn scroll_menu_body(vcx: &mut VisualTestContext) {
    let row = vcx.debug_bounds("probe-row-0").expect("opened");
    vcx.simulate_event(ScrollEvent {
        source: gpui::ScrollSource::Pointer,
        position: row.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Started,
    });
    vcx.run_until_parked();
}

/// Clicks just inside the menu's bottom edge, where its last item sits:
/// the popup ends the anchor gap above the chip, inside its border and
/// edge padding.
fn click_last_menu_item(vcx: &mut VisualTestContext, chip: Bounds<gpui::Pixels>) {
    let header = vcx.debug_bounds("status-menu-header").expect("opened");
    let inset = ANCHOR_GAP + PANEL_CHROME / 2.0 + EDGE_PAD + theme::PAD_SM;
    let position = point(header.center().x, chip.top() - px(inset));
    vcx.simulate_click(position, Modifiers::none());
    vcx.run_until_parked();
}

/// A menu taller than the room above the bar in a short window scrolls
/// instead of being snapped down over the bar and the chip.
#[gpui::test]
fn a_long_menu_stays_above_its_chip_in_a_short_window(cx: &mut TestAppContext) {
    let (chip, mut vcx) = open_at_corner(cx, Popup::LongMenu, 400.0);
    let header = vcx.debug_bounds("status-menu-header").expect("opened");
    assert!(
        header.top() >= px(SNAP_MARGIN),
        "{header:?} runs into the window's top edge"
    );
    assert!(chip_reachable(&mut vcx, chip), "the menu covers {chip:?}");
}

/// Only the body of an overflowing menu scrolls: the header keeps naming
/// the menu and the footer action is reachable without scrolling.
#[gpui::test]
fn a_long_menu_keeps_its_header_and_footer_in_view(cx: &mut TestAppContext) {
    let (chip, mut vcx) = open_at_corner(cx, Popup::LongMenu, 400.0);
    let header = vcx.debug_bounds("status-menu-header").expect("opened");
    let row = vcx.debug_bounds("probe-row-0").expect("opened");
    scroll_menu_body(&mut vcx);
    let row_after = vcx.debug_bounds("probe-row-0").expect("still open");
    assert!(row_after.top() < row.top(), "the body does not scroll");
    let header_after = vcx.debug_bounds("status-menu-header").expect("still open");
    assert_eq!(header, header_after, "the header scrolled with the body");

    let clicked = probe_clicks(&mut vcx);
    click_last_menu_item(&mut vcx, chip);
    assert_eq!(
        clicked.get(),
        Some("footer"),
        "the footer is not at the menu's end"
    );
}

/// The scrollbar of an overflowing menu sits in the rows' trailing
/// padding: a press at the end of a row's content picks that row instead
/// of jumping the scroll.
#[gpui::test]
fn a_long_menus_scrollbar_leaves_its_rows_pressable(cx: &mut TestAppContext) {
    let (_, mut vcx) = open_at_corner(cx, Popup::LongMenu, 400.0);
    let row = vcx.debug_bounds("probe-row-0").expect("opened");
    let clicked = probe_clicks(&mut vcx);
    let position = point(row.right() - px(1.), row.center().y);
    vcx.simulate_click(position, Modifiers::none());
    vcx.run_until_parked();
    assert_eq!(clicked.get(), Some("row 0"), "the scrollbar took the press");
}

fn probe_clicks(vcx: &mut VisualTestContext) -> Rc<Cell<Option<&'static str>>> {
    vcx.update(|window, cx| {
        let probe = window.root::<CornerProbe>().flatten().expect("probe root");
        probe.read(cx).clicked.clone()
    })
}

/// The cap follows the window: shrinking it under an open menu keeps the
/// menu above the chip instead of leaving the taller cap it opened with.
#[gpui::test]
fn an_open_menu_stays_above_its_chip_when_the_window_shrinks(cx: &mut TestAppContext) {
    let (_, mut vcx) = open_at_corner(cx, Popup::LongMenu, 600.0);
    vcx.simulate_resize(size(px(800.), px(400.)));
    vcx.run_until_parked();
    let chip = vcx.debug_bounds("probe-chip").expect("chip painted");
    let header = vcx.debug_bounds("status-menu-header").expect("still open");
    assert!(
        header.top() >= px(SNAP_MARGIN),
        "{header:?} runs into the window's top edge"
    );
    assert!(chip_reachable(&mut vcx, chip), "the menu covers {chip:?}");
}

/// A menu that fits has nothing to scroll: the scrollbar shows only while
/// the content overflows its box, so no scroll means no scrollbar.
#[gpui::test]
fn a_menu_that_fits_does_not_scroll(cx: &mut TestAppContext) {
    let (chip, mut vcx) = open_at_corner(cx, Popup::Menu, 600.0);
    let before = vcx.debug_bounds("probe-row-0").expect("opened");
    scroll_menu_body(&mut vcx);
    let after = vcx.debug_bounds("probe-row-0").expect("still open");
    assert_eq!(before, after, "a menu that fits scrolled");
    assert!(chip_reachable(&mut vcx, chip), "the menu covers {chip:?}");
}
