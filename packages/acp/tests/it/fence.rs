//! Recognizing text that is exactly one fenced code block.

use daruda_acp::fence::single_fenced_block;

#[test]
fn single_fenced_block_cases() {
    for (label, text, truncated, expected) in [
        ("bare fence", "```\nbody\n```", false, Some(("body", None))),
        (
            "tagged fence",
            "```rust\nfn x() {}\n```",
            false,
            Some(("fn x() {}", Some("rust"))),
        ),
        (
            "crlf closer",
            "```\nbody\n```\r",
            false,
            Some(("body", None)),
        ),
        (
            "escalated wrapper",
            "````\n```\ninner\n```\n````",
            false,
            Some(("```\ninner\n```", None)),
        ),
        (
            "nested run disqualifies",
            "```\na\n```\nb\n```",
            false,
            None,
        ),
        ("missing closer", "```\nbody", false, None),
        (
            "truncated waives closer",
            "```\nbody",
            true,
            Some(("body", None)),
        ),
        ("two backticks open nothing", "``\nbody\n``", false, None),
        ("single line", "```", false, None),
    ] {
        assert_eq!(single_fenced_block(text, truncated), expected, "{label}");
    }
}
