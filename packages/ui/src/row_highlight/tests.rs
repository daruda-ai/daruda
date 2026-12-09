use super::*;

#[test]
fn highlight_hunks_unknown_ext_is_plain() {
    use daruda_content::diff::parse_diff_hunks;
    let diff = "@@ -1,2 +1,2 @@\n-old\n+new\n";
    let mut hunks = parse_diff_hunks(diff);
    // Unknown extension → no language → lines left intact, no panic.
    highlight_hunks(&mut hunks, LanguageHint::Extension("unknown_ext_xyz"));
    assert_eq!(hunks[0].lines.len(), 2);
    for line in &hunks[0].lines {
        if let DiffLine::Removed { spans, .. } | DiffLine::Added { spans, .. } = line {
            assert!(spans.is_empty(), "unknown ext should leave spans empty");
        }
    }
}

#[test]
fn highlight_hunks_rust_colours_keyword() {
    use daruda_content::diff::parse_diff_hunks;
    let diff = "@@ -1,1 +1,1 @@\n-let x = 1;\n+let y = 2;\n";
    let mut hunks = parse_diff_hunks(diff);
    highlight_hunks(&mut hunks, LanguageHint::Extension("rs"));

    // Every display line should be fully covered by spans, and the
    // `let` keyword should land in the keyword bucket, not the default.

    let mut saw_keyword = false;
    for line in &hunks[0].lines {
        if let DiffLine::Added { spans, .. } | DiffLine::Removed { spans, .. } = line {
            assert!(!spans.is_empty(), "rust lines should be highlighted");
            let joined: String = spans.iter().map(|s| s.text.as_str()).collect();
            assert!(joined.contains("let"), "spans must cover full content");
            if spans
                .iter()
                .any(|s| s.text.contains("let") && s.bucket == Some(SyntaxBucket::Keyword))
            {
                saw_keyword = true;
            }
        }
    }
    assert!(saw_keyword, "`let` should be coloured as a keyword");
}

#[test]
fn highlight_raw_rows_colours_java_and_aliased_extensions() {
    use daruda_content::diff::{VisualRow, VisualRowKind};
    let make = |content: &str| VisualRow {
        kind: VisualRowKind::Plain,
        line_no_left: String::new(),
        line_no_right: String::new(),
        content: content.to_owned(),
        header_context: String::new(),
        spans: Vec::new(),
        word_changes: Vec::new(),
    };

    // `java` is a registry language name; `hpp` only resolves through
    // the shared alias table. Both must reach a real highlight query.
    for (ext, source) in [("java", "class A { int x = 1; }"), ("hpp", "int x = 1;")] {
        let mut rows = vec![make(source)];
        highlight_raw_rows(&mut rows, LanguageHint::Extension(ext));
        assert!(
            !rows[0].spans.is_empty(),
            "{ext} should be highlighted, got no spans"
        );
    }
}

#[test]
fn highlight_raw_rows_unknown_ext_is_plain() {
    use daruda_content::diff::{VisualRow, VisualRowKind};
    let mut rows = vec![VisualRow {
        kind: VisualRowKind::Plain,
        line_no_left: String::new(),
        line_no_right: String::new(),
        content: "let x = 1;".to_owned(),
        header_context: String::new(),
        spans: Vec::new(),
        word_changes: Vec::new(),
    }];
    highlight_raw_rows(&mut rows, LanguageHint::Extension("unknown_ext_xyz"));
    assert!(rows[0].spans.is_empty());
}

#[test]
fn highlight_raw_rows_colours_multi_line_block_comment() {
    use daruda_content::diff::{VisualRow, VisualRowKind};
    let make = |content: &str| VisualRow {
        kind: VisualRowKind::Plain,
        line_no_left: String::new(),
        line_no_right: String::new(),
        content: content.to_owned(),
        header_context: String::new(),
        spans: Vec::new(),
        word_changes: Vec::new(),
    };

    // A Rust block comment spanning two rows. Whole-document parsing
    // must colour BOTH rows as `comment`; a per-line parse would miss
    // the continuation line — this is the reason the rows are joined.
    let mut rows = vec![make("/* a block comment"), make("that spans lines */")];
    highlight_raw_rows(&mut rows, LanguageHint::Extension("rs"));

    for (i, row) in rows.iter().enumerate() {
        assert!(!row.spans.is_empty(), "row {i} should be highlighted");
        assert!(
            row.spans
                .iter()
                .all(|s| s.bucket == Some(SyntaxBucket::Comment)),
            "row {i} should be entirely comment-bucketed, got {:?}",
            row.spans.iter().map(|s| s.bucket).collect::<Vec<_>>()
        );
    }
}

#[test]
fn selected_palette_changes_the_highlight_colour() {
    use daruda_content::diff::{VisualRow, VisualRowKind};
    let make = || VisualRow {
        kind: VisualRowKind::Plain,
        line_no_left: String::new(),
        line_no_right: String::new(),
        content: "let x = 1;".to_owned(),
        header_context: String::new(),
        spans: Vec::new(),
        word_changes: Vec::new(),
    };

    // The same highlighted row resolved under different palettes must
    // differ somewhere — proving the selection actually drives the
    // colours now that the row stores buckets, not colours.
    let mut highlighted = vec![make()];
    highlight_raw_rows(&mut highlighted, LanguageHint::Extension("rs"));
    let profile = |theme_name: &str| {
        use crate::theme::{SyntaxPalette, syntax_theme_of};
        let theme = syntax_theme_of(SyntaxPalette::from_config_name(theme_name), false);
        highlighted[0]
            .spans
            .iter()
            .map(|s| (s.text.clone(), s.bucket.map(|b| theme.color(b))))
            .collect::<Vec<_>>()
    };

    let daruda = profile("daruda");
    assert_ne!(daruda, profile("one-dark"), "one-dark differs from daruda");
    assert_ne!(
        daruda,
        profile("tokyo-night"),
        "tokyo-night differs from daruda"
    );
    // Unknown / legacy names resolve to the recommended Daruda palette.
    assert_eq!(daruda, profile("base16-ocean.dark"), "legacy name → daruda");
    // Daruda carries a non-color channel on keywords (bold).
    let daruda_theme = crate::theme::syntax_theme_of(Default::default(), false);
    assert!(
            highlighted[0]
                .spans
                .iter()
                .any(|s| s.text.contains("let")
                    && s.bucket.is_some_and(|b| daruda_theme.style(b).bold)),
            "daruda keyword span should be bold"
        );
}

/// Compiling a language's tree-sitter queries is the expensive part of
/// highlighting, and the result is immutable, so every spelling of a
/// language must land on one shared compilation. Without this the markdown
/// viewer paid a full compile per fenced code block.
#[test]
fn a_language_compiles_its_queries_once() {
    let by_ext = build_config(LanguageHint::Extension("rs")).expect("rust via extension");
    let by_name = build_config(LanguageHint::FenceToken("rust")).expect("rust via fence");
    let by_short = build_config(LanguageHint::FenceToken("rs")).expect("rust via short fence");
    assert!(
        std::sync::Arc::ptr_eq(&by_ext, &by_name),
        "`rs` and `rust` compiled separately instead of sharing one config"
    );
    assert!(
        std::sync::Arc::ptr_eq(&by_ext, &by_short),
        "the same spelling compiled twice"
    );

    // A different language must not collide onto the same entry.
    let java = build_config(LanguageHint::Extension("java")).expect("java");
    assert!(
        !std::sync::Arc::ptr_eq(&by_ext, &java),
        "java and rust share a cache entry"
    );
}

/// Reproduction for the "raw file viewer shows no syntax colour" bug.
///
/// The diff path (above) uses daruda's own `tree_sitter_highlight`
/// pipeline and works. The *raw* editor path instead drives
/// gpui_component's built-in `SyntaxHighlighter` (`code_editor("rust")`
/// → `set_value` → `update_highlighter` → `styles`). This exercises that
/// exact path in isolation: build the highlighter the way the editor
/// does and assert it yields coloured spans for rust source. If this
/// fails while the diff test passes, the bug is in the gpui_component
/// highlighter path, not in the language data / registry.
#[test]
fn gpui_raw_editor_highlighter_colours_rust() {
    let code = "fn main() {\n    let x = 1;\n}\n";
    let rope = gpui_component::Rope::from_str(code);

    let mut highlighter = gpui_component::highlighter::SyntaxHighlighter::new("rust");
    highlighter.update(None, &rope, None);

    let theme = gpui_component::highlighter::HighlightTheme::default_dark()
        .as_ref()
        .clone();
    let styles = highlighter.styles(&(0..code.len()), &theme);

    let colored = styles.iter().filter(|(_, s)| s.color.is_some()).count();
    assert!(
        colored > 0,
        "gpui_component SyntaxHighlighter produced no coloured spans for \
             rust (raw editor path is broken): {styles:?}"
    );
}

/// End-to-end reproduction of the reported bug: a `.java` file opened
/// in the **raw** file viewer showed no colour while `.rs` did. Drives
/// the exact chain the pane builds — resolve the extension, hand the
/// name to gpui_component's editor highlighter — for both, so a
/// regression in either the resolver or the registry fails here.
#[test]
fn raw_editor_highlighter_colours_java_like_rust() {
    let cases = [
        ("java", "class A {\n    int x = 1;\n}\n"),
        ("rs", "fn main() {\n    let x = 1;\n}\n"),
    ];
    for (ext, code) in cases {
        let language = crate::highlighter::language_for_extension(ext);
        let mut highlighter = gpui_component::highlighter::SyntaxHighlighter::new(&language);
        highlighter.update(None, &gpui_component::Rope::from_str(code), None);

        let theme = gpui_component::highlighter::HighlightTheme::default_dark()
            .as_ref()
            .clone();
        let styles = highlighter.styles(&(0..code.len()), &theme);
        let colored = styles.iter().filter(|(_, s)| s.color.is_some()).count();
        assert!(
            colored > 0,
            ".{ext} resolved to {language:?} but the raw editor path \
                 produced no coloured spans"
        );
    }

    // The defect itself: `.java` used to resolve to the empty string and
    // the pane opened it as `PLAIN_LANGUAGE`, whose query is empty. Pin
    // that down so the assertions above stay meaningful.
    let (_, java) = cases[0];
    let mut plain =
        gpui_component::highlighter::SyntaxHighlighter::new(crate::highlighter::PLAIN_LANGUAGE);
    plain.update(None, &gpui_component::Rope::from_str(java), None);
    let theme = gpui_component::highlighter::HighlightTheme::default_dark()
        .as_ref()
        .clone();
    assert!(
        plain
            .styles(&(0..java.len()), &theme)
            .iter()
            .all(|(_, s)| s.color.is_none()),
        "the plain language must not colour anything"
    );
}

/// Same as above but with the *daruda* highlight theme the live app
/// installs (`apply_daruda_palette` seeds `style.syntax` from
/// `editor_syntax_colors_of`), not the upstream `default_dark`. Rules out
/// "the theme's `style(name)` mapping returns no colour for daruda's
/// SyntaxColors" as the cause.
#[test]
fn gpui_raw_editor_highlighter_colours_rust_with_daruda_theme() {
    use crate::theme::syntax;

    let code = "fn main() {\n    let x = 1;\n}\n";
    let rope = gpui_component::Rope::from_str(code);

    let mut highlighter = gpui_component::highlighter::SyntaxHighlighter::new("rust");
    highlighter.update(None, &rope, None);

    let mut theme = (*gpui_component::highlighter::HighlightTheme::default_dark()).clone();
    theme.style.syntax = syntax::editor_syntax_colors_of(syntax::SyntaxPalette::Daruda, false);

    let styles = highlighter.styles(&(0..code.len()), &theme);
    let colored = styles.iter().filter(|(_, s)| s.color.is_some()).count();
    assert!(
        colored > 0,
        "daruda highlight theme yields no coloured spans: {styles:?}"
    );
}
