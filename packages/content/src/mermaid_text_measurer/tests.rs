use super::*;

fn style() -> TextStyle {
    TextStyle {
        font_family: Some("\"trebuchet ms\", verdana, arial, sans-serif".to_owned()),
        font_size: 16.0,
        ..Default::default()
    }
}

/// A rasterizer that paints syllables wider than the delegate assumes, so
/// the correction is exercised even where the host fonts already agree.
fn widened() -> HangulCorrectedMeasurer {
    HangulCorrectedMeasurer {
        painted_em: |_| Some(1.25),
        ..Default::default()
    }
}

#[test]
fn latin_text_is_measured_exactly_as_merman_would() {
    let corrected = HangulCorrectedMeasurer::default();
    let plain = DeterministicTextMeasurer::default();
    for text in ["schedule tick", "payload received", "Ingest pipeline", ""] {
        assert_eq!(
            corrected.measure(text, &style()).width,
            plain.measure(text, &style()).width,
            "{text:?} must not be touched"
        );
        assert_eq!(
            corrected
                .measure_wrapped(text, &style(), Some(200.0), WrapMode::SvgLike)
                .width,
            plain
                .measure_wrapped(text, &style(), Some(200.0), WrapMode::SvgLike)
                .width
        );
    }
}

#[test]
fn han_and_kana_are_not_touched_because_merman_already_agrees() {
    let corrected = HangulCorrectedMeasurer::default();
    let plain = DeterministicTextMeasurer::default();
    for text in ["漢字", "ひらがな", "カタカナ", "。！"] {
        assert_eq!(
            corrected.measure(text, &style()).width,
            plain.measure(text, &style()).width,
            "{text:?} is already measured at a full em"
        );
    }
}

/// The oracle is what the rasterizer advances for the syllables, off the
/// same usvg stack that paints them: `box(L·L) − box(L)` cancels bearings.
/// No spaces in the fixture — merman measures those from its Latin table,
/// which this module does not touch, and where no Trebuchet is installed
/// that disagreement outweighs the whole correction.
#[test]
fn the_correction_matches_what_the_rasterizer_advances() {
    let corrected = HangulCorrectedMeasurer::default();
    let plain = DeterministicTextMeasurer::default();
    let label = "스케줄틱발생";
    let family = style().font_family.unwrap_or_default();
    let before = plain.measure(label, &style()).width;
    let after = corrected.measure(label, &style()).width;
    let once = probe_ink_width(label, &family).expect("probe lays out");
    let twice = probe_ink_width(&label.repeat(2), &family).expect("probe lays out");
    let advanced = f64::from(twice - once) / PROBE_FONT_SIZE * style().font_size;

    assert!(before.is_finite() && before > 0.0);
    // Shaping is linear in size, so what is left is float rounding between
    // merman's table and usvg's — one percent is generous.
    let off = (after - advanced).abs();
    assert!(
        off <= advanced / 100.0,
        "corrected to {after}px against {advanced}px advanced — off by {off}px"
    );
}

/// The other half of the same claim: a space costs the label exactly what
/// merman says it does. Whatever the two disagree on there, the correction
/// is the same number of syllables either way.
#[test]
fn spaces_are_left_to_merman() {
    let corrected = widened();
    let plain = DeterministicTextMeasurer::default();
    let spaced = "스케줄 틱 발생";
    let tight = "스케줄틱발생";

    let added =
        |text: &str| corrected.measure(text, &style()).width - plain.measure(text, &style()).width;

    assert!(added(tight) > 0.0, "the fixture must be corrected at all");
    assert_eq!(
        added(spaced),
        added(tight),
        "the same six syllables must draw the same correction"
    );
}

/// A wrapped label's reported width is its longest line, so the correction
/// has to be the longest line's share — not every syllable in the string.
/// The bound below is derived from how many syllables can even fit on that
/// line, so it holds regardless of how the correction is computed.
#[test]
fn a_wrapped_label_is_not_widened_by_the_syllables_on_its_other_lines() {
    let corrected = widened();
    let plain = DeterministicTextMeasurer::default();
    let text = "백그라운드 수집기가 큐를 폴링하여 스키마를 검증하고 저장합니다";
    let narrow = Some(100.0);
    let wrapped = plain.measure_wrapped(text, &style(), narrow, WrapMode::SvgLike);
    assert!(
        wrapped.line_count > 1,
        "fixture must actually wrap (got {} line)",
        wrapped.line_count
    );

    let got = corrected
        .measure_wrapped(text, &style(), narrow, WrapMode::SvgLike)
        .width;
    assert!(got > wrapped.width, "Hangul must still be widened");

    let per_syllable = corrected.hangul_deficit_px("가", &style());
    let advance = corrected.assumed_syllable_advance_px(&style());
    // One syllable of slack for the trailing partial glyph.
    let fits_on_longest_line = (wrapped.width / advance).ceil() + 1.0;
    assert!(
        got - wrapped.width <= fits_on_longest_line * per_syllable,
        "widened by {:.2}px, but at most {:.0} syllables fit the longest line \
             ({:.2}px) — the other lines' syllables are leaking into the box width",
        got - wrapped.width,
        fits_on_longest_line,
        fits_on_longest_line * per_syllable
    );
}

#[test]
fn a_wrapped_label_is_never_wider_than_the_same_label_unwrapped() {
    let corrected = widened();
    let text = "데이터 보관 정책 검증 진행 중";
    let wrapped = corrected
        .measure_wrapped(text, &style(), Some(100.0), WrapMode::SvgLike)
        .width;
    let unwrapped = corrected
        .measure_wrapped(text, &style(), Some(10_000.0), WrapMode::SvgLike)
        .width;
    assert!(
        wrapped <= unwrapped,
        "wrapped {wrapped} must not exceed unwrapped {unwrapped}"
    );
}

#[test]
fn the_correction_scales_with_the_number_of_syllables() {
    let corrected = widened();
    let one = corrected.hangul_deficit_px("가", &style());
    let four = corrected.hangul_deficit_px("가가가가", &style());
    assert!(one > 0.0, "the fixture must be corrected at all");
    assert!(
        (four - 4.0 * one).abs() < 0.01,
        "deficit must be additive ({one} per syllable, but four gave {four})"
    );
}

#[test]
fn jamo_are_left_alone() {
    let corrected = widened();
    assert_eq!(corrected.hangul_deficit_px("ㄱㄴㄷ", &style()), 0.0);
}

#[test]
fn a_syllable_advance_is_probed_from_the_real_font_stack() {
    let em = painted_syllable_advance_em(&style()).expect("probe resolves");
    assert!(
        (0.5..=1.2).contains(&em),
        "a Hangul advance of {em}em is not plausible"
    );
}

#[test]
fn height_is_never_corrected() {
    let corrected = widened();
    let plain = DeterministicTextMeasurer::default();
    assert_eq!(
        corrected.measure("스케줄", &style()).height,
        plain.measure("스케줄", &style()).height
    );
}

/// One measurement operation, applied to either measurer.
type Probe = fn(&dyn TextMeasurer, &str, &TextStyle) -> f64;

/// Every operation the delegate specializes must reach it: a trait default
/// would measure Latin text through a different DOM shape.
#[test]
fn latin_text_matches_the_delegate_on_every_specialized_operation() {
    let corrected = widened();
    let plain = DeterministicTextMeasurer::default();
    let s = style();
    let text = "Ingest  pipeline\ttick";
    let widths: [(&str, Probe); 9] = [
        ("preserved raw", |m, t, s| {
            m.measure_svg_preserved_raw_text_bbox_width_px(t, s)
        }),
        ("preserved tspan", |m, t, s| {
            m.measure_svg_preserved_tspan_text_bbox_width_px(t, s)
        }),
        ("canvas", |m, t, s| m.measure_canvas_text_width_px(t, s)),
        ("html line width", |m, t, s| {
            m.measure_html_line_width_px(t, s)
        }),
        ("html line height", |m, t, s| {
            m.measure_html_line_height_px(t, s)
        }),
        ("raw height", |m, t, s| {
            m.measure_svg_raw_text_bbox_height_px(t, s)
        }),
        ("tspan height", |m, t, s| {
            m.measure_svg_tspan_text_bbox_height_px(t, s)
        }),
        ("calculate width", |m, t, s| {
            m.measure_mermaid_calculate_text_dimensions(t, s).width
        }),
        ("calculate height", |m, t, s| {
            m.measure_mermaid_calculate_text_dimensions(t, s).height
        }),
    ];
    for (name, measure) in widths {
        assert_eq!(
            measure(&corrected, text, &s),
            measure(&plain, text, &s),
            "{name} must match the delegate"
        );
    }
}

#[test]
fn hangul_is_widened_on_every_single_line_width_operation() {
    let corrected = widened();
    let plain = DeterministicTextMeasurer::default();
    let s = style();
    let text = "스케줄틱";
    let deficit = corrected.hangul_deficit_px(text, &s);
    assert!(deficit > 0.0, "the fixture must be corrected at all");
    let widths: [(&str, Probe); 5] = [
        ("preserved raw", |m, t, s| {
            m.measure_svg_preserved_raw_text_bbox_width_px(t, s)
        }),
        ("preserved tspan", |m, t, s| {
            m.measure_svg_preserved_tspan_text_bbox_width_px(t, s)
        }),
        ("canvas", |m, t, s| m.measure_canvas_text_width_px(t, s)),
        ("html line width", |m, t, s| {
            m.measure_html_line_width_px(t, s)
        }),
        ("calculate width", |m, t, s| {
            m.measure_mermaid_calculate_text_dimensions(t, s).width
        }),
    ];
    for (name, measure) in widths {
        let added = measure(&corrected, text, &s) - measure(&plain, text, &s);
        assert!(
            (added - deficit).abs() < 0.01,
            "{name} added {added}px, expected {deficit}px"
        );
    }
}
