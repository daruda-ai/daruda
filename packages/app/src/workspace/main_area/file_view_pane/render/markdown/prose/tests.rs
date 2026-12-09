use super::*;

fn text_part<'parts, 'spans>(parts: &'parts [ProsePart<'spans>]) -> &'parts CompiledText {
    let [ProsePart::Text(text)] = parts else {
        panic!("expected one text part");
    };
    text
}

fn style_for<'a>(text: &'a CompiledText, needle: &str) -> &'a InlineStyle {
    let start = text.text.find(needle).expect("text contains needle");
    &text
        .style_runs
        .iter()
        .find(|run| run.range.start <= start && start < run.range.end)
        .expect("style covers needle")
        .style
}

#[test]
fn nested_inline_styles_compile_into_one_text_part() {
    let spans = vec![
        MdSpan::Text("plain ".into()),
        MdSpan::Bold(vec![
            MdSpan::Text("bold ".into()),
            MdSpan::Link {
                children: vec![
                    MdSpan::Text("linked ".into()),
                    MdSpan::Italic(vec![MdSpan::Text("nested".into())]),
                ],
                url: "https://example.com".into(),
            },
        ]),
        MdSpan::Text(" ".into()),
        MdSpan::Code("code".into()),
        MdSpan::Text(" ".into()),
        MdSpan::Strikethrough(vec![MdSpan::Text("strike".into())]),
    ];

    let parts = compile_prose(&spans);
    let compiled = text_part(&parts);
    assert_eq!(compiled.text, "plain bold linked nested code strike");
    assert!(style_for(compiled, "bold").bold);
    let nested = style_for(compiled, "nested");
    assert!(nested.bold && nested.italic && nested.link);
    assert!(style_for(compiled, "code").code);
    assert!(style_for(compiled, "strike").strikethrough);
    assert_eq!(compiled.link_ranges, vec![11..24]);
    assert_eq!(compiled.link_urls, vec!["https://example.com"]);
}

#[test]
fn rendered_ranges_stay_on_utf8_boundaries() {
    let spans = vec![MdSpan::Link {
        children: vec![MdSpan::Text("한글🙂".into())],
        url: "https://example.com/ko".into(),
    }];
    let parts = compile_prose(&spans);
    let compiled = text_part(&parts);

    assert_eq!(compiled.link_ranges, vec![0..compiled.text.len()]);
    for range in compiled
        .style_runs
        .iter()
        .map(|run| &run.range)
        .chain(compiled.link_ranges.iter())
    {
        assert!(compiled.text.is_char_boundary(range.start));
        assert!(compiled.text.is_char_boundary(range.end));
    }
}

#[test]
fn adjacent_links_keep_their_url_indices() {
    let spans = vec![
        MdSpan::Link {
            children: vec![MdSpan::Text("first".into())],
            url: "https://example.com/first".into(),
        },
        MdSpan::Link {
            children: vec![MdSpan::Text("second".into())],
            url: "https://example.com/second".into(),
        },
    ];
    let parts = compile_prose(&spans);
    let compiled = text_part(&parts);

    assert_eq!(compiled.text, "firstsecond");
    assert_eq!(compiled.link_ranges, vec![0..5, 5..11]);
    assert_eq!(
        compiled.link_urls,
        vec!["https://example.com/first", "https://example.com/second"]
    );

    // Two links to the *same* URL are still two ranges. Merging them by URL
    // would pass the assertions above, so this is the case that pins the
    // per-link identity the compiler tracks.
    let same = [
        MdSpan::Link {
            children: vec![MdSpan::Text("one".into())],
            url: "https://example.com/x".into(),
        },
        MdSpan::Link {
            children: vec![MdSpan::Text("two".into())],
            url: "https://example.com/x".into(),
        },
    ];
    let parts = compile_prose(&same);
    let compiled = text_part(&parts);
    assert_eq!(compiled.link_ranges, vec![0..3, 3..6]);
    assert_eq!(
        compiled.link_urls,
        vec!["https://example.com/x", "https://example.com/x"]
    );
}

#[test]
fn breaks_are_absorbed_into_text() {
    let spans = vec![
        MdSpan::Text("soft".into()),
        MdSpan::SoftBreak,
        MdSpan::Text("break".into()),
        MdSpan::HardBreak,
        MdSpan::Text("next".into()),
    ];
    let parts = compile_prose(&spans);
    let compiled = text_part(&parts);
    assert_eq!(compiled.text, "soft break\nnext");
}

#[test]
fn only_images_flush_text() {
    let spans = vec![
        MdSpan::Text("before".into()),
        MdSpan::Image {
            url: "missing.png".into(),
            alt: "fallback".into(),
            slot: 0,
        },
        MdSpan::Bold(vec![MdSpan::Text("after".into())]),
    ];
    let parts = compile_prose(&spans);

    assert_eq!(parts.len(), 3);
    assert!(matches!(&parts[0], ProsePart::Text(text) if text.text == "before"));
    assert!(
        matches!(&parts[1], ProsePart::Image(image) if image.alt == "fallback" && image.slot == 0 && image.link_url.is_none())
    );
    assert!(matches!(&parts[2], ProsePart::Text(text) if text.text == "after"));
}

/// The colour and the click come from the same decision, so a link this
/// host cannot open loses both. Only the colour tells the reader a span is
/// a link — underline is off by design — so keeping it on an unopenable
/// link would promise a click that goes nowhere.
#[test]
fn an_unopenable_link_is_neither_coloured_nor_clickable() {
    let spans = vec![
        MdSpan::Link {
            children: vec![MdSpan::Code("CLAUDE.md".into())],
            url: "./CLAUDE.md".into(),
        },
        MdSpan::Text(" and ".into()),
        MdSpan::Link {
            children: vec![MdSpan::Text("docs".into())],
            url: "https://example.com".into(),
        },
    ];
    let parts = compile_prose(&spans);
    let compiled = text_part(&parts);

    let relative = style_for(compiled, "CLAUDE.md");
    assert!(!relative.link, "a relative link is not a link to this host");
    assert!(relative.code, "it still renders as the code span it is");
    assert!(style_for(compiled, "docs").link);
    assert_eq!(compiled.link_urls, vec!["https://example.com"]);
    assert_eq!(compiled.link_ranges, vec![14..18]);
}

/// The same decision reaches the image path, which builds its own click
/// target from `link_url` rather than from a text range.
#[test]
fn an_unopenable_link_around_an_image_is_dropped() {
    let spans = vec![MdSpan::Link {
        children: vec![MdSpan::Image {
            url: "thumb.png".into(),
            alt: "thumbnail".into(),
            slot: 0,
        }],
        url: "./doc.md".into(),
    }];

    let parts = compile_prose(&spans);
    let [ProsePart::Image(image)] = parts.as_slice() else {
        panic!("expected one image part");
    };
    assert_eq!(image.link_url, None);
}

#[test]
fn images_preserve_the_surrounding_link() {
    let spans = vec![MdSpan::Link {
        children: vec![MdSpan::Image {
            url: "thumb.png".into(),
            alt: "thumbnail".into(),
            slot: 0,
        }],
        url: "https://example.com/full".into(),
    }];

    let parts = compile_prose(&spans);
    let [ProsePart::Image(image)] = parts.as_slice() else {
        panic!("expected one image part");
    };
    assert_eq!(image.link_url, Some("https://example.com/full"));
}

#[test]
fn style_runs_are_sorted_non_overlapping_and_in_bounds() {
    let spans = vec![
        MdSpan::Text("a".into()),
        MdSpan::Bold(vec![MdSpan::Text("한".into())]),
        MdSpan::Italic(vec![MdSpan::Text("🙂".into())]),
    ];
    let parts = compile_prose(&spans);
    let compiled = text_part(&parts);
    let mut end = 0;
    for run in &compiled.style_runs {
        assert_eq!(run.range.start, end);
        assert!(run.range.end <= compiled.text.len());
        end = run.range.end;
    }
    assert_eq!(end, compiled.text.len());
}

/// Debug builds catch the caller; the assertion is all there is to check,
/// since it fires before the separator the release build falls back to.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "paragraph breaks must be split before compile_prose")]
fn paragraph_breaks_are_rejected() {
    let _ = compile_prose(&[MdSpan::ParagraphBreak]);
}

/// The other half, reachable only under `cargo test --release`: with the
/// assertion compiled out the separator is what stops the two paragraphs'
/// words from running together, so it needs a test of its own rather than
/// sitting behind a `should_panic` that never reaches it.
#[cfg(not(debug_assertions))]
#[test]
fn a_paragraph_break_still_separates_words_in_release() {
    let spans = [
        MdSpan::Text("before".into()),
        MdSpan::ParagraphBreak,
        MdSpan::Text("after".into()),
    ];
    let parts = compile_prose(&spans);
    assert_eq!(text_part(&parts).text, "before\nafter");
}
