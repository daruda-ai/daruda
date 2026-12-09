use serde_json::json;

use super::*;

fn source_language(kind: ToolKindView, raw_input: Value) -> Option<&'static str> {
    match classify_text_output(kind, &Some(raw_input)) {
        TextOutputKind::Source { language } => language,
        TextOutputKind::Markdown => panic!("expected Source"),
    }
}

#[test]
fn a_read_with_a_file_path_is_source_in_the_extension_s_language() {
    assert_eq!(
        source_language(ToolKindView::Read, json!({"file_path": "src/main.rs"})),
        Some("rust")
    );
    assert_eq!(
        source_language(ToolKindView::Read, json!({"file_path": "a/b.py"})),
        Some("python")
    );
}

#[test]
fn a_read_of_an_unknown_extension_is_still_source_without_a_language() {
    assert_eq!(
        source_language(ToolKindView::Read, json!({"file_path": "x.unknownext"})),
        None
    );
    assert_eq!(
        source_language(ToolKindView::Read, json!({"file_path": "LICENSE"})),
        None
    );
}

#[test]
fn output_without_a_read_target_stays_markdown() {
    // Not a file-reading tool, even with a path in its input.
    assert_eq!(
        classify_text_output(ToolKindView::Execute, &Some(json!({"file_path": "x.rs"}))),
        TextOutputKind::Markdown
    );
    // `Read` classifies by intent, so a listing/glob lands there with no
    // single file to call source.
    assert_eq!(
        classify_text_output(ToolKindView::Read, &Some(json!({"pattern": "*.rs"}))),
        TextOutputKind::Markdown
    );
    assert_eq!(
        classify_text_output(ToolKindView::Read, &Some(json!({"path": "src"}))),
        TextOutputKind::Markdown
    );
    assert_eq!(
        classify_text_output(ToolKindView::Read, &Some(json!({"file_path": ""}))),
        TextOutputKind::Markdown
    );
    assert_eq!(
        classify_text_output(ToolKindView::Read, &None),
        TextOutputKind::Markdown
    );
}

/// The block `retype_as_source` produces for a Rust read, so every case
/// below asserts on the shape the host actually receives.
fn retyped(text: &str, truncated_from: Option<usize>) -> ToolOutputBlock {
    let mut block = ToolOutputBlock::Text {
        text: text.to_string(),
        truncated_from,
    };
    retype_as_source(&mut block, Some("rust"));
    block
}

/// Just the normalized body of [`retyped`].
fn body_of(text: &str, truncated_from: Option<usize>) -> String {
    let ToolOutputBlock::SourceText { text, .. } = retyped(text, truncated_from) else {
        panic!("a Text block must retype to SourceText");
    };
    text
}

#[test]
fn line_number_gutters_are_stripped_only_when_every_line_has_one() {
    for (raw, expected) in [
        // A fenced, line-numbered read loses both the fence and the numbers.
        (
            "```\n1\tfn main() {}\n2\t// end\n```",
            "fn main() {}\n// end",
        ),
        // The measured shape an adapter that does not markdown-escape sends —
        // and the one whose `cat -n` gutter used to survive to the render.
        (
            "   1\tfn main() {}\n   2\tlet x = 1;",
            "fn main() {}\nlet x = 1;",
        ),
        ("fn main() {}\nlet x = 1;", "fn main() {}\nlet x = 1;"),
        // Arrow-style gutters are stripped too.
        (
            "  12\u{2192}let x = 1;\n  13\u{2192}let y = 2;",
            "let x = 1;\nlet y = 2;",
        ),
        // One line lacks a prefix → strip nothing rather than mangle the rest.
        (
            "```\n1\tnumbered\nplain line\n```",
            "1\tnumbered\nplain line",
        ),
    ] {
        assert_eq!(body_of(raw, None), expected, "{raw:?}");
    }
}

#[test]
fn a_truncated_read_unwraps_without_a_closing_fence() {
    // The byte cap cuts from the tail, so the terminator is already gone.
    assert_eq!(
        body_of("```\n1\tfn main() {}\n2\tlet x =", Some(999_999)),
        "fn main() {}\nlet x ="
    );
}

#[test]
fn an_escalated_wrapper_unwraps_but_a_file_s_own_fence_pair_does_not() {
    // Four backticks around a body holding three: the wrapper is the fence.
    assert_eq!(
        body_of("````\n```sh\nls\n```\n````", None),
        "```sh\nls\n```"
    );
    // A markdown file that merely opens and closes with a fence of the same
    // run stays whole — unwrapping would delete two of its own lines.
    let own_fences = "```\ncode\n```\nprose\n```\nmore\n```";
    assert_eq!(body_of(own_fences, None), own_fences);
}

#[test]
fn a_read_carries_its_language_and_truncation_through() {
    assert_eq!(
        retyped("fn main() {}", Some(70_000)),
        ToolOutputBlock::SourceText {
            text: "fn main() {}".to_string(),
            language: Some("rust".to_string()),
            truncated_from: Some(70_000),
        }
    );
}

#[test]
fn a_non_text_block_is_left_alone() {
    let mut block = ToolOutputBlock::RawText {
        text: "  1\tnot a file\n".to_string(),
        truncated_from: None,
    };
    let before = block.clone();
    retype_as_source(&mut block, Some("rust"));
    assert_eq!(block, before);
}
