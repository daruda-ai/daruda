//! Recognizing text that is exactly one fenced code block.
//!
//! Shared by the adapter-output normalizer here, which unwraps a fence the
//! adapter put around a file it read, and the chat pane, which classifies tool
//! output blocks; both must agree on what counts as a single fence.

/// Backticks a code fence needs at minimum, per CommonMark.
const MIN_FENCE_TICKS: usize = 3;

/// The body and language tag of `text` when it is *exactly* one fenced code
/// block: an opening run of at least [`MIN_FENCE_TICKS`] backticks with an
/// optional language token, a closing line of only backticks at least as long as
/// that run, and nothing outside the two.
///
/// `truncated` waives the closing fence: the 64 KiB output cap cuts from the
/// tail, so the largest blocks arrive with their terminator already gone.
///
/// A body line whose own backtick run reaches the opening length disqualifies
/// the block: two concatenated fences and a nested fence are indistinguishable
/// here, and mis-reading either would splice unrelated text together. A
/// shorter run is body content, which is how an escalated wrapper (four
/// backticks around a body holding three) still qualifies.
pub fn single_fenced_block(text: &str, truncated: bool) -> Option<(&str, Option<&str>)> {
    let (open, rest) = text.split_once('\n')?;
    let (ticks, tag) = fence_open(open)?;
    let body = match rest.rsplit_once('\n') {
        Some((body, close)) if is_closing_fence(close, ticks) => body,
        _ if truncated => rest,
        _ => return None,
    };
    if body.lines().any(|line| backtick_run(line) >= ticks) {
        return None;
    }
    Some((body, tag))
}

/// The backtick-run length and language token of a fence-opening line — the
/// token is `None` for a bare fence, `Some(first word)` for an info string.
/// `None` overall for a line that opens no fence.
fn fence_open(line: &str) -> Option<(usize, Option<&str>)> {
    let ticks = backtick_run(line);
    if ticks < MIN_FENCE_TICKS {
        return None;
    }
    Some((ticks, line[ticks..].split_whitespace().next()))
}

/// Length of `line`'s leading backtick run.
fn backtick_run(line: &str) -> usize {
    line.bytes().take_while(|b| *b == b'`').count()
}

/// A line closing a fence opened with `open_ticks` backticks: nothing but
/// backticks, and at least as long as the opener. Trailing whitespace is
/// tolerated — CommonMark allows it on a closer, as does a CRLF line ending.
fn is_closing_fence(line: &str, open_ticks: usize) -> bool {
    let run = backtick_run(line);
    run >= open_ticks && run == line.trim_end().len()
}

#[cfg(test)]
mod tests {
    use super::single_fenced_block;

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
}
