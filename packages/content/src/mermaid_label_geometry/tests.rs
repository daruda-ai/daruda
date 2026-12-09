use super::*;

/// Minimal reproduction of merman's state-diagram shape: a 23px band at the
/// origin, with the text origin pushed to the band's center on top of the
/// `dy="1.1em"` baseline offset the markup already carries.
const STATE_SHAPE: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60">"#,
    r#"<style>text{font-family:Arial;font-size:16px}</style>"#,
    r#"<g class="edgeLabel" transform="translate(100, 30)">"#,
    r#"<g class="label" transform="translate(-40, -11.5)"><g>"#,
    r#"<rect class="background" style="stroke: none" x="0" y="0" width="80" height="23"/>"#,
    r#"<g transform="translate(40, 11.5)">"#,
    r#"<text y="-10.1" text-anchor="middle"><tspan x="0" y="-0.1em" dy="1.1em">hello</tspan></text>"#,
    r#"</g></g></g></g></svg>"#,
);

/// merman's flowchart/class shape: Mermaid's left-anchored band kept as-is
/// while the text is centered, so the glyphs sit half a label width left.
const FLOWCHART_SHAPE: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60">"#,
    r#"<style>text{font-family:Arial;font-size:16px}</style>"#,
    r#"<g class="edgeLabel" transform="translate(100, 30)">"#,
    r#"<g class="label" transform="translate(-40, -11.5)"><g>"#,
    r#"<rect class="background" x="-2" y="-1" width="80" height="23"/>"#,
    r#"<text y="-10.1" text-anchor="middle"><tspan x="0" y="-0.1em" dy="1.1em">hello</tspan></text>"#,
    r#"</g></g></g></svg>"#,
);

/// The rasterizer's own options, so a test measures what the app paints.
fn options() -> usvg::Options<'static> {
    crate::visual::usvg_options()
}

/// Absolute band and glyph boxes of the single label in `svg`.
fn geometry(svg: &str) -> (Box2, Box2) {
    let tree = usvg::Tree::from_str(svg, &options()).expect("parses");
    let (mut rect, mut text) = (None, None);
    fn walk(group: &usvg::Group, rect: &mut Option<Box2>, text: &mut Option<Box2>) {
        for node in group.children() {
            match node {
                usvg::Node::Path(p) => *rect = Some(Box2::from_rect(p.abs_bounding_box())),
                usvg::Node::Text(t) => *text = Some(Box2::from_rect(t.abs_bounding_box())),
                usvg::Node::Group(inner) => walk(inner, rect, text),
                usvg::Node::Image(_) => {}
            }
        }
    }
    walk(tree.root(), &mut rect, &mut text);
    (rect.expect("band"), text.expect("glyphs"))
}

fn assert_glyphs_inside_band(svg: &str) {
    let (band, glyphs) = geometry(svg);
    assert!(
        glyphs.x >= band.x - NEGLIGIBLE_PX
            && glyphs.y >= band.y - NEGLIGIBLE_PX
            && glyphs.x + glyphs.w <= band.x + band.w + NEGLIGIBLE_PX
            && glyphs.y + glyphs.h <= band.y + band.h + NEGLIGIBLE_PX,
        "glyphs ({}, {}, {}x{}) escape band ({}, {}, {}x{})",
        glyphs.x,
        glyphs.y,
        glyphs.w,
        glyphs.h,
        band.x,
        band.y,
        band.w,
        band.h
    );
}

#[test]
fn state_shape_paints_glyphs_below_its_band_before_alignment() {
    let (band, glyphs) = geometry(STATE_SHAPE);
    assert!(
        glyphs.y + glyphs.h > band.y + band.h + 1.0,
        "expected the unaligned state shape to overflow downwards"
    );
}

#[test]
fn state_shape_glyphs_land_inside_the_band() {
    assert_glyphs_inside_band(&align_label_backgrounds(STATE_SHAPE, &options()));
}

#[test]
fn flowchart_shape_paints_glyphs_left_of_its_band_before_alignment() {
    let (band, glyphs) = geometry(FLOWCHART_SHAPE);
    assert!(
        glyphs.x < band.x - 1.0,
        "expected the unaligned flowchart shape to overflow leftwards"
    );
}

#[test]
fn flowchart_shape_glyphs_land_inside_the_band() {
    assert_glyphs_inside_band(&align_label_backgrounds(FLOWCHART_SHAPE, &options()));
}

#[test]
fn band_center_is_preserved_so_it_keeps_masking_its_edge() {
    for shape in [STATE_SHAPE, FLOWCHART_SHAPE] {
        let before = geometry(shape).0.center();
        let after = geometry(&align_label_backgrounds(shape, &options()))
            .0
            .center();
        assert!(
            (before.0 - after.0).abs() < NEGLIGIBLE_PX
                && (before.1 - after.1).abs() < NEGLIGIBLE_PX,
            "band center moved from {before:?} to {after:?}"
        );
    }
}

#[test]
fn band_grows_to_cover_glyphs_wider_than_the_estimate() {
    // A band deliberately measured 20px too narrow for its text, the way a
    // CJK label lands when merman's metrics have no data for the glyphs.
    let narrow = FLOWCHART_SHAPE.replace(r#"width="80""#, r#"width="20""#);
    let (before, glyphs) = geometry(&narrow);
    assert!(glyphs.w > before.w, "fixture must start too narrow");
    let after = align_label_backgrounds(&narrow, &options());
    assert_glyphs_inside_band(&after);
    assert!(
        geometry(&after).0.w >= glyphs.w + 2.0 * BACKGROUND_PADDING - NEGLIGIBLE_PX,
        "band should grow to the glyph box plus mermaid's padding"
    );
}

#[test]
fn band_is_never_shrunk_below_the_reserved_slot() {
    let wide = FLOWCHART_SHAPE.replace(r#"width="80""#, r#"width="300""#);
    let after = align_label_backgrounds(&wide, &options());
    assert!(
        (geometry(&after).0.w - 300.0).abs() < NEGLIGIBLE_PX,
        "a band wider than its glyphs is the layout's reserved slot, not an error"
    );
}

#[test]
fn documents_without_a_background_band_are_returned_untouched() {
    let svg = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50">"#,
        r#"<rect x="0" y="0" width="10" height="10"/></svg>"#,
    );
    assert_eq!(align_label_backgrounds(svg, &options()), svg);
}

#[test]
fn already_aligned_documents_are_returned_untouched() {
    let aligned = align_label_backgrounds(STATE_SHAPE, &options());
    assert_eq!(align_label_backgrounds(&aligned, &options()), aligned);
}

#[test]
fn scan_skips_a_band_whose_text_sits_outside_its_group() {
    // `</g>` between the rect and the text means the text belongs to the
    // next label, so pairing them would move the wrong glyphs.
    let svg = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50">"#,
        r#"<g><rect class="background" x="0" y="0" width="10" height="10"/></g>"#,
        r#"<text y="0">x</text></svg>"#,
    );
    assert!(scan_labels(svg).is_empty());
}

#[test]
fn scan_pairs_a_band_across_the_state_text_wrapper() {
    let labels = scan_labels(STATE_SHAPE);
    assert_eq!(labels.len(), 1);
    assert!(STATE_SHAPE[labels[0].text_element.clone()].starts_with("<text"));
    assert_eq!(labels[0].rect_local.w, 80.0);
}

/// Diagram kinds that emit a `.background` band, plus a Hangul label — the
/// case merman's metric tables have no data for.
const REAL_DIAGRAMS: &[(&str, &str)] = &[
    (
        "state",
        "stateDiagram-v2\n  A --> B: schedule tick\n  B --> C: payload received\n",
    ),
    (
        "state hangul",
        "stateDiagram-v2\n  A --> B: 스케줄 틱 발생\n  B --> C: 검증 통과\n",
    ),
    (
        "state multiline",
        "stateDiagram-v2\n  A --> B: first line<br/>second line\n",
    ),
    (
        "flowchart",
        "flowchart TD\n  A[start] -->|schedule tick| B[next]\n",
    ),
    (
        "class",
        "classDiagram\n  Collector --> Validator : payload received\n",
    ),
    ("er", "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n"),
];

/// The SVG the app actually ships for `source`, before alignment.
fn render_real(source: &str) -> String {
    crate::visual::render_mermaid_svg(source, &crate::test_palette())
        .expect("diagram should render")
}

/// Absolute band and glyph boxes of every label, paired through the module's
/// own probe ids.
fn label_boxes(svg: &str) -> Vec<(Box2, Box2)> {
    let labels = scan_labels(svg);
    let measured = measure(&inject_probe_ids(svg, &labels), &options()).expect("probed parse");
    (0..labels.len())
        .filter_map(|i| {
            measured
                .backgrounds
                .get(&i)
                .zip(measured.texts.get(&i))
                .map(|(r, t)| (*r, *t))
        })
        .collect()
}

/// How far the glyphs escape their band, worst side.
fn worst_overflow(band: Box2, glyphs: Box2) -> f32 {
    [
        band.x - glyphs.x,
        glyphs.x + glyphs.w - (band.x + band.w),
        band.y - glyphs.y,
        glyphs.y + glyphs.h - (band.y + band.h),
    ]
    .into_iter()
    .fold(0.0, f32::max)
}

#[test]
fn real_diagram_labels_paint_inside_their_band_after_alignment() {
    for (name, source) in REAL_DIAGRAMS {
        let aligned = align_label_backgrounds(&render_real(source), &options());
        let boxes = label_boxes(&aligned);
        assert!(!boxes.is_empty(), "{name}: no label band was measured");
        for (band, glyphs) in boxes {
            assert!(
                worst_overflow(band, glyphs) <= NEGLIGIBLE_PX,
                "{name}: glyphs escape their band by {}px",
                worst_overflow(band, glyphs)
            );
        }
    }
}

/// Signal for retiring this module: merman still mis-places its label bands,
/// so the alignment above is load-bearing. When this fails, upstream has
/// fixed the geometry and [`align_label_backgrounds`] can be dropped along
/// with its call in `visual::render_mermaid_raster`.
#[test]
fn merman_still_mis_places_label_bands_without_alignment() {
    let worst = REAL_DIAGRAMS
        .iter()
        .flat_map(|(_, source)| label_boxes(&render_real(source)))
        .map(|(band, glyphs)| worst_overflow(band, glyphs))
        .fold(0.0, f32::max);
    assert!(
        worst > 1.0,
        "merman now places label bands on their glyphs (worst overflow {worst}px) — \
             drop this module and its call in visual::render_mermaid_raster"
    );
}

#[test]
fn attr_f32_does_not_match_a_longer_attribute_name() {
    let tag = r#"<rect stroke-width="3" x="7" width="9"/>"#;
    assert_eq!(attr_f32(tag, "x"), Some(7.0));
    assert_eq!(attr_f32(tag, "width"), Some(9.0));
}

#[test]
fn resized_rect_tag_keeps_the_bands_class_and_style() {
    let tag =
        r#"<rect class="background" style="stroke: none" x="0" y="0" width="80" height="23"/>"#;
    let out = resized_rect_tag(
        tag,
        Box2 {
            x: -1.5,
            y: -2.0,
            w: 90.0,
            h: 25.0,
        },
    );
    assert!(out.contains(r#"class="background""#));
    assert!(out.contains(r#"style="stroke: none""#));
    assert!(out.contains(r#"x="-1.5""#));
    assert!(out.contains(r#"height="25""#));
}
