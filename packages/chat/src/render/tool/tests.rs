use super::labels::{ICON_THINK, tool_kind_label};
use super::output::zoomable_image;
use super::*;

fn think_call(raw_input: Option<serde_json::Value>) -> ToolCallItem {
    ToolCallItem {
        id: "t".into(),
        title: "Guardian Review".into(),
        kind: ToolKindView::Think,
        tool_name: None,
        status: ToolStatusView::Completed,
        diffs: Vec::new(),
        output: Vec::new(),
        raw_input,
        parent_tool_id: None,
        locations: Vec::new(),
        exit: None,
    }
}

/// Both arrive as `Think`, so the kind alone cannot tell a spawned agent
/// from a reasoning tool — the glyph is what carries the difference.
#[test]
fn a_subagent_launch_and_a_plain_think_call_take_different_glyphs() {
    let subagent = think_call(Some(serde_json::json!({ "subagent_type": "explorer" })));
    let plain = think_call(None);
    assert_eq!(tool_icon(&subagent), IconName::Bot.path());
    assert_eq!(tool_icon(&plain).as_ref(), ICON_THINK);
}

/// A call that is neither a subagent launch nor an MCP tool takes its glyph
/// straight off the kind table.
#[test]
fn a_non_think_kind_reads_off_the_kind_table() {
    let call = ToolCallItem {
        kind: ToolKindView::Execute,
        ..think_call(None)
    };
    assert_eq!(tool_icon(&call), tool_kind_icon(ToolKindView::Execute));
}

#[test]
fn header_label_prefers_tool_name_over_kind() {
    // The agent's own tool name wins: "Bash" reads better than the generic
    // "Execute" kind, and the leading icon still carries the kind.
    let call = ToolCallItem {
        tool_name: Some("Bash".into()),
        kind: ToolKindView::Execute,
        ..think_call(None)
    };
    assert_eq!(tool_header_label(&call), "Bash");
}

#[test]
fn header_label_falls_back_to_kind_without_tool_name() {
    // No tool name (e.g. an adapter that omits it) → the kind label, same as
    // before this feature. Locale-independent: compare against the kind label
    // rather than a hardcoded string.
    let call = ToolCallItem {
        kind: ToolKindView::Execute,
        ..think_call(None)
    };
    assert_eq!(
        tool_header_label(&call),
        tool_kind_label(ToolKindView::Execute)
    );
}

/// A native launch carries no tool name, and its `Think` kind is the one
/// label that misreads — the card holds a delegated agent, not reasoning.
#[test]
fn header_label_names_a_nameless_launch_a_subagent() {
    let launch = think_call(Some(
        serde_json::json!({ "subagent_type": "code-reviewer" }),
    ));
    assert!(launch.is_subagent_launch(), "the fixture must be a launch");
    assert_eq!(
        tool_header_label(&launch),
        s::agent_chat::tool_kind_subagent()
    );
    assert_ne!(
        tool_header_label(&launch),
        tool_kind_label(ToolKindView::Think),
        "the kind label is what this replaces"
    );
    // An adapter that names the tool itself keeps its own word for it.
    let named = ToolCallItem {
        tool_name: Some("Task".into()),
        ..think_call(Some(
            serde_json::json!({ "subagent_type": "code-reviewer" }),
        ))
    };
    assert_eq!(tool_header_label(&named), "Task");
}

#[test]
fn multiline_title_summarizes_to_first_line() {
    assert_eq!(
        tool_title_summary("Read src/main.rs\nlines 1-40"),
        "Read src/main.rs…"
    );
}

#[test]
fn single_line_title_is_unchanged() {
    assert_eq!(tool_title_summary("Search TODO"), "Search TODO");
}

#[test]
fn trailing_only_newline_does_not_add_ellipsis() {
    // A trailing newline (or a blank/whitespace second line) hides no real
    // content, so the title is returned as-is — no misleading "…".
    assert_eq!(tool_title_summary("Read foo\n"), "Read foo\n");
    assert_eq!(tool_title_summary("Read foo\n   "), "Read foo\n   ");
}

#[test]
fn exit_badge_hidden_when_no_exit_reported() {
    assert_eq!(exit_badge_label(&None), None);
}

#[test]
fn exit_badge_hidden_for_clean_exit() {
    let exit = Some(CommandExit {
        code: Some(0),
        signal: None,
    });
    assert_eq!(exit_badge_label(&exit), None);
}

#[test]
fn exit_badge_hidden_for_empty_report() {
    // Reported but carrying nothing usable — treat the same as absent.
    let exit = Some(CommandExit {
        code: None,
        signal: None,
    });
    assert_eq!(exit_badge_label(&exit), None);
}

#[test]
fn exit_badge_shown_for_nonzero_code() {
    let exit = Some(CommandExit {
        code: Some(1),
        signal: None,
    });
    assert_eq!(
        exit_badge_label(&exit),
        Some(s::agent_chat::tool_exit_code(1))
    );
}

#[test]
fn exit_badge_shown_for_signal_only() {
    let exit = Some(CommandExit {
        code: None,
        signal: Some("SIGKILL".to_string()),
    });
    assert_eq!(
        exit_badge_label(&exit),
        Some(s::agent_chat::tool_exit_signal("SIGKILL"))
    );
}

/// A tool image wider than its card shrinks to the card *and its height
/// shrinks with it*: the box it occupies is the image, with no blank band
/// above or below. `img` derives a definite height from the declared width
/// before `max_w_full` narrows it, so a height left to `img` keeps the
/// unshrunk value and `ObjectFit::Contain` letterboxes the bitmap inside it.
#[gpui::test]
async fn a_shrunk_tool_image_keeps_its_aspect_ratio(cx: &mut gpui::TestAppContext) {
    use gpui::{InteractiveElement as _, VisualTestContext};

    const CARD_W: f32 = 400.;
    // Twice as wide as the card, and short enough that the 600px height
    // cap cannot be what decides the answer.
    let raster = daruda_content::visual::RasterImage {
        width: 800,
        height: 400,
        bgra: vec![0; 800 * 400 * 4],
        scale: 1.0,
    };
    let image = CachedImage::from_raster(raster).expect("valid raster");

    struct Probe(CachedImage);
    impl gpui::Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(CARD_W)).flex().flex_col().child(
                div()
                    .debug_selector(|| "image-box".into())
                    .child(zoomable_image("probe-image", &self.0)),
            )
        }
    }

    crate::test_support::init_gpui_component(cx);
    let (_, vcx) = cx.add_window_view(|_, _| Probe(image));
    vcx.run_until_parked();
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let bounds = VisualTestContext::debug_bounds(vcx, "image-box").expect("painted");
    assert_eq!(
        bounds.size.width,
        px(CARD_W),
        "the image shrinks to the card"
    );
    assert_eq!(
        bounds.size.height,
        px(CARD_W / 2.),
        "an 800x400 image shrunk to {CARD_W}px wide must be {}px tall, not \
         letterboxed inside its unshrunk height",
        CARD_W / 2.
    );
}

/// The other axis of the same rule: an image taller than the height cap is
/// laid out at the width that makes it exactly the cap tall, so the box is
/// still the image — no band beside it for a click to land on.
#[gpui::test]
async fn a_height_capped_tool_image_keeps_its_aspect_ratio(cx: &mut gpui::TestAppContext) {
    use gpui::{InteractiveElement as _, VisualTestContext};

    let cap = theme::MD_IMAGE_MAX_HEIGHT;
    // Ten times taller than wide, and narrow enough that the card's width
    // cannot be what decides the answer.
    let raster = daruda_content::visual::RasterImage {
        width: 100,
        height: 1000,
        bgra: vec![0; 100 * 1000 * 4],
        scale: 1.0,
    };
    let image = CachedImage::from_raster(raster).expect("valid raster");

    struct Probe(CachedImage);
    impl gpui::Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // `items_start`: a stretched child would report the column's
            // width, not the hit target's.
            div().w(px(800.)).flex().flex_col().items_start().child(
                div()
                    .debug_selector(|| "click-box".into())
                    .child(zoomable_image("probe-image", &self.0)),
            )
        }
    }

    crate::test_support::init_gpui_component(cx);
    let (_, vcx) = cx.add_window_view(|_, _| Probe(image));
    vcx.run_until_parked();
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let bounds = VisualTestContext::debug_bounds(vcx, "click-box").expect("painted");
    assert_eq!(
        bounds.size.height,
        px(cap),
        "the image is capped at {cap}px"
    );
    assert_eq!(
        bounds.size.width,
        px(cap / 10.),
        "a 1:10 image capped at {cap}px tall must be {}px wide",
        cap / 10.
    );
}
