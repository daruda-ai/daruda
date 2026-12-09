use gpui::{Context, TestAppContext, VisualTestContext, Window, point, px};

use super::*;
use crate::test_support::init_gpui_component;
use daruda_content::visual::RasterImage;
use daruda_ui::WindowExt as _;

const KEY: u64 = 7;
const SOURCE: &str = "flowchart TD\n  A[hello]\n";
/// Card width for the probe. Deliberately far wider than the probe bitmap
/// (100 logical px) so the blank strip beside the diagram is clickable.
const CARD_W: f32 = 400.0;

fn selector(name: &str) -> &'static str {
    Box::leak(format!("{name}-{KEY}").into_boxed_str())
}

/// The action row is two equal buttons plus one gap, so the quarter and
/// three-quarter points land inside the first and last button whatever
/// size the theme gives them.
fn nth_quarter(row: gpui::Bounds<gpui::Pixels>, quarter: f32) -> gpui::Point<gpui::Pixels> {
    point(row.left() + row.size.width * quarter, row.center().y)
}

struct CardProbe {
    image: CachedImage,
}

impl gpui::Render for CardProbe {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "mermaid-card".into())
            .w(px(CARD_W))
            .child(mermaid_diagram_card(KEY, SOURCE, &self.image, 0.0, cx))
    }
}

/// Mount the real card in a `Root`-wrapped window and hand back its painted
/// bounds. Nothing is hovered yet, so the action row is still invisible.
fn mounted_card(cx: &mut TestAppContext) -> (VisualTestContext, gpui::Bounds<gpui::Pixels>) {
    init_gpui_component(cx);
    let raster = RasterImage {
        width: 200,
        height: 100,
        bgra: vec![255; 200 * 100 * 4],
        scale: 2.0,
    };
    let image = CachedImage::from_raster(raster).expect("probe image converts");
    let window = cx.add_window(|window, cx| {
        let probe = cx.new(|_| CardProbe { image });
        daruda_ui::Root::new(probe, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();
    let card = vcx.debug_bounds("mermaid-card").expect("card painted");
    (vcx, card)
}

/// [`mounted_card`] plus the hover that reveals the action row, and that
/// row's painted bounds.
fn hovered_action_row(cx: &mut TestAppContext) -> (VisualTestContext, gpui::Bounds<gpui::Pixels>) {
    let (mut vcx, card) = mounted_card(cx);
    vcx.simulate_mouse_move(card.center(), None, Default::default());
    vcx.run_until_parked();
    let row = vcx
        .debug_bounds(selector("mermaid-actions"))
        .expect("action row painted once the card is hovered");
    (vcx, row)
}

/// The action row floats over the diagram, whose own click opens the
/// lightbox. Copying must not open it too — gpui delivers the click to
/// every hitbox under the pointer unless a handler stops propagation.
#[gpui::test]
async fn copy_button_does_not_also_open_the_lightbox(cx: &mut TestAppContext) {
    let (mut cx, row) = hovered_action_row(cx);
    // Copy is the last of the two buttons.
    let copy = nth_quarter(row, 0.75);
    cx.simulate_mouse_move(copy, None, Default::default());
    cx.run_until_parked();
    cx.simulate_click(copy, Default::default());
    cx.run_until_parked();

    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(
        copied.as_deref(),
        Some(SOURCE),
        "the copy button must still copy the diagram source"
    );
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "copying must not also open the lightbox"
    );
}

/// The zoom button sits over the same diagram click target, so without
/// stopped propagation it opens the lightbox twice — invisible on screen,
/// but it takes two dismissals to close.
#[gpui::test]
async fn zoom_button_opens_exactly_one_lightbox(cx: &mut TestAppContext) {
    let (mut cx, row) = hovered_action_row(cx);
    // Zoom is the first of the two buttons.
    let zoom = nth_quarter(row, 0.25);
    cx.simulate_mouse_move(zoom, None, Default::default());
    cx.run_until_parked();
    cx.simulate_click(zoom, Default::default());
    cx.run_until_parked();

    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the zoom button must open the lightbox"
    );
    cx.update(|window, cx| window.close_dialog(cx));
    cx.run_until_parked();
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "one dismissal must close it — a second stacked dialog was opened"
    );
}

/// The lightbox belongs to the diagram, not to the card: a diagram narrower
/// than the card leaves a blank strip beside it, and clicking that strip
/// must do nothing. The click target used to stretch the full card width.
#[gpui::test]
async fn only_the_diagram_itself_opens_the_lightbox(cx: &mut TestAppContext) {
    let (mut cx, card) = mounted_card(cx);
    let diagram = cx
        .debug_bounds(selector("mermaid-open"))
        .expect("diagram click target painted");
    assert!(
        diagram.right() < card.right(),
        "the probe must leave blank card space beside the diagram \
             (diagram={diagram:?}, card={card:?})"
    );

    let blank = point(
        diagram.right() + (card.right() - diagram.right()) / 2.0,
        diagram.center().y,
    );
    cx.simulate_click(blank, Default::default());
    cx.run_until_parked();
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "blank card space beside the diagram must not open the lightbox"
    );

    cx.simulate_click(diagram.center(), Default::default());
    cx.run_until_parked();
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the diagram itself must still open the lightbox"
    );
}
