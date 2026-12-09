use super::*;

fn options() -> resvg::usvg::Options<'static> {
    crate::visual::usvg_options()
}

#[test]
fn appends_the_rule_to_an_existing_style_block() {
    let svg = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#,
        r#"<style>#merman{fill:#000;}</style></svg>"#,
    );
    let out = suppress_label_text_stroke(svg);
    assert!(out.contains("#merman{fill:#000;}tspan,text{stroke:none !important;}</style>"));
}

#[test]
fn creates_a_style_block_when_none_exists() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"></svg>"#;
    let out = suppress_label_text_stroke(svg);
    assert!(out.contains("<style>tspan,text{stroke:none !important;}</style>"));
}

/// Reproduces the state-diagram bug directly: a `.highlighted>*` rule
/// strokes the label `<g>` (a direct child of the highlighted node),
/// and that stroke inherits into the tspan.
#[test]
fn cancels_a_stroke_inherited_from_a_direct_child_selector() {
    let svg = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">"#,
        r#"<style>.highlighted>*{fill:#d4f8d4;stroke:#2d8a2d;stroke-width:2px;}</style>"#,
        r#"<g class="highlighted"><g class="label" transform="translate(20,20)">"#,
        r#"<text><tspan id="probe">Running</tspan></text></g></g></svg>"#,
    );

    let before = resvg::usvg::Tree::from_str(svg, &options()).expect("parses");
    assert!(
        first_span_stroke(&before).is_some(),
        "fixture must reproduce the bug: the span must inherit a stroke before the fix"
    );

    let fixed = suppress_label_text_stroke(svg);
    let after = resvg::usvg::Tree::from_str(&fixed, &options()).expect("parses");
    assert!(
        first_span_stroke(&after).is_none(),
        "no span should have a stroke once the rule is applied"
    );
}

/// ER's `foreignObject`-fallback labels are bare `<text>` elements with
/// no nested `<tspan>` at all — the rule must reach those too, not just
/// `tspan`, or a future stroke-leak on that path would slip through.
#[test]
fn cancels_a_stroke_on_a_bare_text_element_with_no_tspan() {
    let svg = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">"#,
        r#"<style>.highlighted>*{fill:#d4f8d4;stroke:#2d8a2d;stroke-width:2px;}</style>"#,
        r#"<g class="highlighted"><text id="probe">CUSTOMER</text></g></svg>"#,
    );

    let before = resvg::usvg::Tree::from_str(svg, &options()).expect("parses");
    assert!(
        first_span_stroke(&before).is_some(),
        "fixture must reproduce the bug for a bare <text> element too"
    );

    let fixed = suppress_label_text_stroke(svg);
    let after = resvg::usvg::Tree::from_str(&fixed, &options()).expect("parses");
    assert!(first_span_stroke(&after).is_none());
}

/// Whether the first text span found anywhere in `tree` resolves a
/// stroke — the direct, unambiguous signal for this bug (unlike text
/// bounding boxes, which usvg's own docs note are never pixel-tight).
fn first_span_stroke(tree: &resvg::usvg::Tree) -> Option<resvg::usvg::Stroke> {
    fn find(group: &resvg::usvg::Group) -> Option<resvg::usvg::Stroke> {
        for node in group.children() {
            match node {
                resvg::usvg::Node::Text(text) => {
                    for chunk in text.chunks() {
                        for span in chunk.spans() {
                            if let Some(stroke) = span.stroke() {
                                return Some(stroke.clone());
                            }
                        }
                    }
                }
                resvg::usvg::Node::Group(inner) => {
                    if let Some(found) = find(inner) {
                        return Some(found);
                    }
                }
                _ => {}
            }
        }
        None
    }
    find(tree.root())
}

/// The real production case: a state diagram whose `classDef` also sets
/// `stroke:` on a highlighted node renders its label with no stroke
/// once this pass runs. Current merman no longer leaks the stroke here,
/// so this only guards the shipped output; the synthetic fixtures above
/// carry the reproduction.
#[test]
fn real_state_diagram_classdef_stroke_no_longer_bleeds_into_the_label() {
    let source = "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Running\n  Running --> [*]\n  class Running highlighted\n  classDef highlighted fill:#d4f8d4,stroke:#2d8a2d,stroke-width:2px\n";
    let palette = crate::test_palette();
    let svg = crate::visual::render_mermaid_svg(source, &palette).expect("svg");

    let fixed = suppress_label_text_stroke(&svg);
    let after = resvg::usvg::Tree::from_str(&fixed, &options()).expect("parses");
    assert!(first_span_stroke(&after).is_none());
}
