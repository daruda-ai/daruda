use super::*;

fn can_highlight(name: &str) -> bool {
    highlightable_config(name).is_some()
}

#[test]
fn command_grammars_keep_their_highlight_queries_valid() {
    for (name, language) in [
        (
            "bash",
            tree_sitter::Language::from(tree_sitter_bash::LANGUAGE),
        ),
        (
            "python",
            tree_sitter::Language::from(tree_sitter_python::LANGUAGE),
        ),
    ] {
        let config = highlightable_config(name).unwrap();
        assert_eq!(config.language, Some(language));
        tree_sitter_highlight::HighlightConfiguration::new(
            config.language.unwrap(),
            name,
            &config.highlights,
            &config.injections,
            &config.locals,
        )
        .unwrap();
    }
}

#[test]
fn resolves_extensions_the_registry_knows_by_name() {
    // Regression: `.java` fell through a hand-maintained table to the
    // empty string and the raw file viewer opened it as plain text,
    // while `.rs` — the one extension the table listed — highlighted.
    assert_eq!(language_for_extension("java"), "java");
    assert_eq!(language_for_extension("rs"), "rust");
    assert_eq!(language_for_extension("rb"), "ruby");
    assert_eq!(language_for_extension("scala"), "scala");
    assert_eq!(language_for_extension("sql"), "sql");
    assert_eq!(language_for_extension("zig"), "zig");
    assert_eq!(language_for_extension("ex"), "elixir");
    assert_eq!(language_for_extension("scss"), "css");
}

#[test]
fn resolves_aliases_whose_extension_differs_from_the_language() {
    // `.jsx` used to resolve to the literal `"jsx"`, which is not a
    // registered language — the highlighter fell back to plain text.
    assert_eq!(language_for_extension("jsx"), "javascript");
    assert_eq!(language_for_extension("mjs"), "javascript");
    assert_eq!(language_for_extension("cts"), "typescript");
    assert_eq!(language_for_extension("hpp"), "cpp");
    assert_eq!(language_for_extension("h"), "c");
    assert_eq!(language_for_extension("zsh"), "bash");
    assert_eq!(language_for_extension("exs"), "elixir");
}

#[test]
fn resolves_canonical_language_names_and_falls_back_otherwise() {
    assert_eq!(language_for_name("rust"), "rust");
    assert_eq!(language_for_name("bash"), "bash");
    // A fence token no grammar is registered under.
    assert_eq!(language_for_name("console"), PLAIN_LANGUAGE);
    // Registered grammar, no highlight query shipped upstream.
    assert_eq!(language_for_name("swift"), PLAIN_LANGUAGE);
    assert_eq!(language_for_name(""), PLAIN_LANGUAGE);
}

#[test]
fn unknown_and_query_less_languages_fall_back_to_plain() {
    assert_eq!(language_for_extension(""), PLAIN_LANGUAGE);
    assert_eq!(language_for_extension("unknown_ext_xyz"), PLAIN_LANGUAGE);
    // Registered grammar, no highlight query shipped upstream — must
    // report plain rather than a name that silently highlights nothing.
    assert_eq!(language_for_extension("swift"), PLAIN_LANGUAGE);
    assert_eq!(language_for_extension("cs"), PLAIN_LANGUAGE);
}

/// Languages the shared table names that this registry cannot colour:
/// the grammar is bundled but its upstream crate ships no highlight
/// query. Listing them explicitly is what keeps the typo guard below
/// sharp — a misspelt language name would otherwise look exactly like
/// one of these and pass unnoticed. When a query lands upstream, delete
/// the entry; the test then proves the language works.
const KNOWN_UNSUPPORTED: &[&str] = &["csharp", "graphql", "proto", "swift"];

#[test]
fn shared_table_names_are_spelled_correctly() {
    for (extension, name) in daruda_core::language::EXTENSION_LANGUAGES {
        if KNOWN_UNSUPPORTED.contains(name) {
            assert_eq!(
                language_for_extension(extension),
                PLAIN_LANGUAGE,
                "{name:?} is listed as unsupported but now highlights — \
                     drop it from KNOWN_UNSUPPORTED"
            );
            continue;
        }
        assert!(
            can_highlight(name),
            "{extension:?} points at {name:?}, which this registry cannot \
                 highlight — a typo, or a new entry for KNOWN_UNSUPPORTED"
        );
        assert_eq!(
            language_for_extension(extension),
            *name,
            "{extension:?} must resolve to the canonical name it declares"
        );
    }
}

#[test]
fn every_highlightable_language_is_reachable_by_extension() {
    // The completeness guard the registry drives: a grammar added
    // upstream must not land unreachable from the file viewer. If this
    // fails, add the extension(s) for the named language to
    // `daruda_core::language::EXTENSION_LANGUAGES` — or list it below
    // with a reason.
    //
    // Injection-only grammars are never opened as a file of their own:
    // markdown embeds `markdown_inline`, JS/TS embed `jsdoc`.
    const NOT_A_FILE_TYPE: &[&str] = &["markdown_inline", "jsdoc"];

    let reachable: std::collections::HashSet<&str> = daruda_core::language::EXTENSION_LANGUAGES
        .iter()
        .map(|(_, name)| *name)
        .collect();

    let mut checked = 0;
    for name in LanguageRegistry::singleton().languages() {
        if !can_highlight(&name) || NOT_A_FILE_TYPE.contains(&name.as_ref()) {
            continue;
        }
        assert!(
            reachable.contains(name.as_ref()),
            "language {name:?} can highlight but no file extension maps to it"
        );
        checked += 1;
    }
    // Without this the loop would pass vacuously if the registry ever
    // stopped reporting its languages.
    assert!(
        checked > 15,
        "only {checked} languages checked — the registry looks empty"
    );
}

#[test]
fn every_resolved_name_is_highlightable() {
    // The contract the call sites rely on: whatever comes back either
    // highlights or is explicitly plain. Nothing in between.
    for ext in [
        "rs", "java", "py", "go", "ts", "tsx", "jsx", "toml", "json", "yml", "md", "html", "css",
        "sh", "c", "hpp", "rb", "sql", "zig", "scala", "swift", "cs", "nope",
    ] {
        let name = language_for_extension(ext);
        assert!(
            can_highlight(&name) || name == PLAIN_LANGUAGE,
            "{ext} resolved to {name:?}, which neither highlights nor is plain"
        );
    }
}
