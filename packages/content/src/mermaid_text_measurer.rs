//! Text measurement merman uses for mermaid layout, corrected for Hangul.
//!
//! The deterministic measurer supplies wrapping and Unicode widths. Match its
//! Hangul advance to the font selected by the same usvg stack that paints the
//! output. When both already agree, the correction is zero.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use merman::svg::{DeterministicTextMeasurer, TextMeasurer, TextMetrics, TextStyle, WrapMode};

/// Hangul Syllables. The Jamo blocks are left alone: merman already advances
/// those a full em, matching the rasterizer.
const HANGUL_SYLLABLES: std::ops::RangeInclusive<char> = '\u{AC00}'..='\u{D7A3}';

/// Font size for the advance probe. Advances scale linearly with size in usvg,
/// so one large probe gives a precise em ratio for every size.
const PROBE_FONT_SIZE: f64 = 100.0;

/// Representative syllable for the probe. Any syllable does: a face that covers
/// the block covers it uniformly.
const PROBE_SYLLABLE: &str = "가";

/// The measurer merman should lay diagrams out with.
pub(super) fn host_text_measurer() -> std::sync::Arc<dyn TextMeasurer + Send + Sync> {
    std::sync::Arc::new(HangulCorrectedMeasurer::default())
}

struct HangulCorrectedMeasurer {
    delegate: DeterministicTextMeasurer,
    /// Painted syllable advance in em. Injectable so tests can exercise the
    /// correction on hosts whose fonts already agree with the delegate.
    painted_em: fn(&TextStyle) -> Option<f64>,
}

impl Default for HangulCorrectedMeasurer {
    fn default() -> Self {
        Self {
            delegate: DeterministicTextMeasurer::default(),
            painted_em: painted_syllable_advance_em,
        }
    }
}

impl HangulCorrectedMeasurer {
    /// Width merman under-counts for the Hangul in `text`, in px. Zero for text
    /// without Hangul syllables, so non-Korean diagrams are untouched.
    fn hangul_deficit_px(&self, text: &str, style: &TextStyle) -> f64 {
        let syllables = text
            .chars()
            .filter(|c| HANGUL_SYLLABLES.contains(c))
            .count();
        if syllables == 0 {
            return 0.0;
        }
        let Some(painted_em) = (self.painted_em)(style) else {
            return 0.0;
        };
        let assumed = self.assumed_syllable_advance_px(style);
        syllables as f64 * (painted_em * style.font_size - assumed)
    }

    /// What the delegate itself advances per syllable: the width it adds for a
    /// second copy of the same glyph. Asking beats hardcoding its table.
    fn assumed_syllable_advance_px(&self, style: &TextStyle) -> f64 {
        let one = self.delegate.measure(PROBE_SYLLABLE, style).width;
        let two = self
            .delegate
            .measure(&PROBE_SYLLABLE.repeat(2), style)
            .width;
        two - one
    }

    /// Correct a single-line measurement: the whole string is on one line, so
    /// the deficit applies in full.
    fn corrected(&self, mut metrics: TextMetrics, text: &str, style: &TextStyle) -> TextMetrics {
        metrics.width += self.hangul_deficit_px(text, style);
        metrics
    }

    /// Correct a *wrapped* measurement, whose width is the longest line rather
    /// than the whole string. Adding the whole string's deficit would inflate the
    /// box by the syllables sitting on every other line — half a box too wide for
    /// a six-line label. Scale by the factor the correction applies to the
    /// unwrapped string instead, which is exact when the text fits one line and
    /// tracks the longest line's share of the Hangul otherwise.
    fn scaled(&self, mut metrics: TextMetrics, text: &str, style: &TextStyle) -> TextMetrics {
        let deficit = self.hangul_deficit_px(text, style);
        if deficit == 0.0 {
            return metrics;
        }
        let unwrapped = self.delegate.measure(text, style).width;
        if unwrapped <= 0.0 {
            return metrics;
        }
        metrics.width *= (unwrapped + deficit) / unwrapped;
        metrics
    }
}

impl TextMeasurer for HangulCorrectedMeasurer {
    fn measure(&self, text: &str, style: &TextStyle) -> TextMetrics {
        self.corrected(self.delegate.measure(text, style), text, style)
    }

    fn measure_wrapped(
        &self,
        text: &str,
        style: &TextStyle,
        max_width: Option<f64>,
        wrap_mode: WrapMode,
    ) -> TextMetrics {
        // The delegate still decides the line breaks from its own widths, so a
        // Korean label can wrap up to one word later than it should. The width
        // it reports is corrected, which is what sizes the box.
        self.scaled(
            self.delegate
                .measure_wrapped(text, style, max_width, wrap_mode),
            text,
            style,
        )
    }

    fn measure_wrapped_with_raw_width(
        &self,
        text: &str,
        style: &TextStyle,
        max_width: Option<f64>,
        wrap_mode: WrapMode,
    ) -> (TextMetrics, Option<f64>) {
        let (metrics, raw) = self
            .delegate
            .measure_wrapped_with_raw_width(text, style, max_width, wrap_mode);
        // `raw` is the unwrapped width of the whole string, so it takes the full
        // deficit; `metrics.width` is the longest line and is scaled.
        let deficit = self.hangul_deficit_px(text, style);
        (self.scaled(metrics, text, style), raw.map(|w| w + deficit))
    }

    fn measure_svg_text_computed_length_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_text_computed_length_px(text, style)
            + self.hangul_deficit_px(text, style)
    }

    /// Split the correction evenly across both extents. Exact for the centered
    /// anchors these bbox probes are used for; for a left-anchored run it shifts
    /// the reported box by half the deficit, which only feeds viewport sizing.
    fn measure_svg_text_bbox_x(&self, text: &str, style: &TextStyle) -> (f64, f64) {
        let (left, right) = self.delegate.measure_svg_text_bbox_x(text, style);
        let half = self.hangul_deficit_px(text, style) / 2.0;
        (left + half, right + half)
    }

    fn measure_svg_text_bbox_x_with_ascii_overhang(
        &self,
        text: &str,
        style: &TextStyle,
    ) -> (f64, f64) {
        let (left, right) = self
            .delegate
            .measure_svg_text_bbox_x_with_ascii_overhang(text, style);
        let half = self.hangul_deficit_px(text, style) / 2.0;
        (left + half, right + half)
    }

    fn measure_svg_title_bbox_x(&self, text: &str, style: &TextStyle) -> (f64, f64) {
        let (left, right) = self.delegate.measure_svg_title_bbox_x(text, style);
        let half = self.hangul_deficit_px(text, style) / 2.0;
        (left + half, right + half)
    }

    fn measure_svg_simple_text_bbox_width_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_simple_text_bbox_width_px(text, style)
            + self.hangul_deficit_px(text, style)
    }

    fn measure_svg_raw_text_bbox_width_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_raw_text_bbox_width_px(text, style)
            + self.hangul_deficit_px(text, style)
    }

    fn measure_svg_simple_text_bbox_width_for_wrap_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_simple_text_bbox_width_for_wrap_px(text, style)
            + self.hangul_deficit_px(text, style)
    }

    fn measure_svg_simple_text_bbox_height_px(&self, text: &str, style: &TextStyle) -> f64 {
        // Line height comes from the font size, not the glyph widths.
        self.delegate
            .measure_svg_simple_text_bbox_height_px(text, style)
    }

    // The delegate overrides the operations below with its own geometry; the
    // trait defaults would route them through a different DOM shape. The
    // streaming `begin_*` probes stay `None` so every line reaches these
    // corrected complete measurements.

    fn measure_svg_preserved_raw_text_bbox_width_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_preserved_raw_text_bbox_width_px(text, style)
            + self.hangul_deficit_px(text, style)
    }

    fn measure_svg_preserved_tspan_text_bbox_width_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_preserved_tspan_text_bbox_width_px(text, style)
            + self.hangul_deficit_px(text, style)
    }

    fn measure_canvas_text_width_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate.measure_canvas_text_width_px(text, style)
            + self.hangul_deficit_px(text, style)
    }

    fn measure_html_line_width_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate.measure_html_line_width_px(text, style) + self.hangul_deficit_px(text, style)
    }

    fn measure_mermaid_calculate_text_dimensions(
        &self,
        text: &str,
        style: &TextStyle,
    ) -> TextMetrics {
        self.corrected(
            self.delegate
                .measure_mermaid_calculate_text_dimensions(text, style),
            text,
            style,
        )
    }

    fn measure_html_line_height_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate.measure_html_line_height_px(text, style)
    }

    fn measure_svg_raw_text_bbox_height_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_raw_text_bbox_height_px(text, style)
    }

    fn measure_svg_tspan_text_bbox_height_px(&self, text: &str, style: &TextStyle) -> f64 {
        self.delegate
            .measure_svg_tspan_text_bbox_height_px(text, style)
    }
}

/// Advance of one Hangul syllable, in em, as the rasterizer's font stack paints
/// it. Probed once per font family; `None` when the probe can't be laid out.
///
/// Keyed by family alone: Hangul faces advance their syllables uniformly across
/// weights, and mermaid only varies weight for emphasis inside a label.
fn painted_syllable_advance_em(style: &TextStyle) -> Option<f64> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<f64>>>> = OnceLock::new();
    let family = style.font_family.clone().unwrap_or_default();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    // A poisoned lock only means another thread panicked mid-probe; the map is
    // still a valid cache, so keep using it rather than failing the diagram.
    let mut cache = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(cached) = cache.get(&family) {
        return *cached;
    }
    let probed = probe_syllable_advance_em(&family);
    cache.insert(family, probed);
    probed
}

/// Difference between the ink of two syllables and one, which is exactly one
/// advance — side bearings cancel out.
fn probe_syllable_advance_em(family: &str) -> Option<f64> {
    let one = probe_ink_width(PROBE_SYLLABLE, family)?;
    let two = probe_ink_width(&PROBE_SYLLABLE.repeat(2), family)?;
    Some(f64::from(two - one) / PROBE_FONT_SIZE)
}

fn probe_ink_width(text: &str, family: &str) -> Option<f32> {
    let family = if family.trim().is_empty() {
        "sans-serif".to_owned()
    } else {
        family.to_owned()
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="400"><text x="0" y="200" font-family="{}" font-size="{PROBE_FONT_SIZE}">{text}</text></svg>"#,
        family.replace('"', "&quot;")
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &super::visual::usvg_options()).ok()?;
    fn first_text(group: &resvg::usvg::Group) -> Option<f32> {
        for node in group.children() {
            match node {
                resvg::usvg::Node::Text(text) => return Some(text.abs_bounding_box().width()),
                resvg::usvg::Node::Group(inner) => {
                    if let Some(width) = first_text(inner) {
                        return Some(width);
                    }
                }
                _ => {}
            }
        }
        None
    }
    first_text(tree.root())
}

#[cfg(test)]
mod tests;
