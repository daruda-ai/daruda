//! Forces every mermaid label's text to render with no stroke.
//!
//! merman's `classDef`/`style` CSS for some diagram types (state diagrams'
//! `.CLASS>*{fill:...;stroke:...}` universal *direct-child* selector, in
//! particular) targets every direct child of a highlighted node — which
//! includes the label's own `<g>` wrapper, not just its shape. `stroke` is
//! an inherited SVG property, so it flows from that `<g>` down into the
//! label's `<tspan>`s: the glyphs get outlined in the classDef's stroke
//! color, reading as a thick/bold blob instead of plain text. Flowchart's
//! own `classDef` CSS is scoped precisely to shape tags (`.hl rect{...}`,
//! `.hl polygon{...}`, …) and never hits this; state diagrams' broader
//! selector does.
//!
//! No mermaid diagram type is ever meant to render text with a visible
//! stroke — every readable sample this app ships is plain single-color
//! text. Rather than replicate merman's selector logic per diagram type
//! (fragile across its versions, and this module would need to learn a new
//! quirk each time one surfaces), this forces the actually-intended
//! behavior directly: no `tspan` or `<text>` ever paints a stroke,
//! unconditionally.

use std::fmt::Write as _;

/// A `stroke:none` override for every `tspan` and bare `<text>` (ER's
/// `foreignObject`-fallback labels have no nested `tspan` at all), appended
/// to `svg`'s `<style>` block. A direct match on the element itself always
/// wins over an inherited value regardless of the inherited rule's
/// specificity, so this reliably cancels a stroke leaking down from any
/// ancestor — the mechanism doesn't need to be known, only that it's
/// inherited.
const RULE: &str = "tspan,text{stroke:none !important;}";

/// Rewrite `svg` so no label text renders a stroke, creating a `<style>`
/// block right after the root `<svg>` tag if none exists.
pub(super) fn suppress_label_text_stroke(svg: &str) -> String {
    if let Some(pos) = svg.rfind("</style>") {
        let mut out = String::with_capacity(svg.len() + RULE.len());
        out.push_str(&svg[..pos]);
        out.push_str(RULE);
        out.push_str(&svg[pos..]);
        out
    } else if let Some(svg_tag_end) = svg.find("<svg").and_then(|s| tag_end(svg, s)) {
        let mut out = String::with_capacity(svg.len() + RULE.len() + "<style></style>".len());
        out.push_str(&svg[..svg_tag_end]);
        let _ = write!(out, "<style>{RULE}</style>");
        out.push_str(&svg[svg_tag_end..]);
        out
    } else {
        svg.to_owned()
    }
}

/// End offset (exclusive) of the tag starting at `start`, including its `>`.
fn tag_end(svg: &str, start: usize) -> Option<usize> {
    svg[start..].find('>').map(|i| start + i + 1)
}

#[cfg(test)]
mod tests;
