//! Reclassify a tool's text output when it is one file's verbatim contents, and
//! undo the wrapping the adapter and the tool put around those bytes.
//!
//! The Claude ACP adapter wraps every tool text result in a *language-less*
//! ``` ``` ``` fence (`markdownEscape`), and a `Read` body arrives in `cat -n`
//! format (`NNN\t<code>` / `NNN→<code>`). Neither belongs to the file: the fence
//! is transport, the numbers are the tool's own gutter. Both are stripped here
//! and the block is retyped [`ToolOutputBlock::SourceText`] carrying the
//! language the read target's extension implies.
//!
//! The language rides as a field rather than a fence tag because an adapter that
//! sends the file *unfenced* needs exactly the same treatment — so neither the
//! classification nor the language may depend on a fence being present.
//!
//! Pure + GPUI-free: `&str` in, `String`/enum out, unit-tested in isolation.

use serde_json::Value;

use crate::model::{ToolKindView, ToolOutputBlock};

/// How a tool's text output has to be rendered.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TextOutputKind {
    /// One file's verbatim contents. `language` is what the read target's
    /// extension implies, `None` when it is absent or unrecognized.
    Source { language: Option<&'static str> },
    /// Markdown, the ACP spec's default for tool text.
    Markdown,
}

/// Raw-input key naming the single file a tool read.
///
/// Deliberately narrower than [`crate::mapping`]'s display-only summary
/// allowlist: `path` is also the natural input for directory/list-style tools
/// that adapters can classify as `Read`, so it is not enough proof that the
/// output is one file's contents.
const READ_FILE_PATH_KEY: &str = "file_path";

/// Classify a tool's *text* output.
///
/// [`TextOutputKind::Source`] needs both a file-reading tool and a path in its
/// input, and the file path is the load-bearing half: `ToolKindView::Read`
/// classifies by intent, so a directory listing or a glob lands there too and
/// that output is not one file's contents. Command output, search results, and
/// fetches stay markdown.
pub(crate) fn classify_text_output(
    kind: ToolKindView,
    raw_input: &Option<Value>,
) -> TextOutputKind {
    if kind != ToolKindView::Read {
        return TextOutputKind::Markdown;
    }
    let Some(path) = read_path(raw_input) else {
        return TextOutputKind::Markdown;
    };
    TextOutputKind::Source {
        language: language_of(path),
    }
}

/// The file path a tool's raw input names, if [`READ_FILE_PATH_KEY`] carries a
/// non-empty string.
fn read_path(raw_input: &Option<Value>) -> Option<&str> {
    let object = raw_input.as_ref()?.as_object()?;
    let value = object.get(READ_FILE_PATH_KEY)?.as_str()?;
    (!value.is_empty()).then_some(value)
}

/// The source language `path`'s extension implies.
///
/// Extension → language is shared with the app so this crate and the file
/// viewer agree on what a given extension is. Whether the host can actually
/// colour that language is the host's call, not this crate's — an unknown name
/// renders un-highlighted, the same as none.
fn language_of(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.').map(|(_, e)| e)?;
    daruda_core::language::from_extension(ext)
}

/// Retype `block` as [`ToolOutputBlock::SourceText`] when it is a `Text` block,
/// stripping the adapter's fence and the tool's line-number prefixes. Other
/// block kinds are left alone: only markdown-escaped text carries that wrapping,
/// and a `RawText` block came from a terminal sideband rather than a file.
pub(crate) fn retype_as_source(block: &mut ToolOutputBlock, language: Option<&'static str>) {
    let ToolOutputBlock::Text {
        text,
        truncated_from,
    } = block
    else {
        return;
    };
    *block = ToolOutputBlock::SourceText {
        text: normalize_source_output(text, truncated_from.is_some()),
        language: language.map(str::to_string),
        truncated_from: *truncated_from,
    };
}

/// Drop a single enclosing code fence and any `cat -n` line-number prefixes, so
/// what is left is the file's own bytes.
///
/// `truncated` waives the closing fence: `bounded_text` cuts from the tail, so
/// the largest reads arrive with their terminator already gone.
fn normalize_source_output(text: &str, truncated: bool) -> String {
    strip_line_numbers(unwrap_fence(text, truncated).unwrap_or(text))
}

/// The body inside one enclosing bare code fence, or `None` when `text` is not
/// that shape. The adapter never tags the fence it adds, so a tagged block is
/// the file's own content and stays whole.
fn unwrap_fence(text: &str, truncated: bool) -> Option<&str> {
    match crate::fence::single_fenced_block(text, truncated)? {
        (body, None) => Some(body),
        (_, Some(_)) => None,
    }
}

/// Strip a `cat -n`-style line-number prefix from every body line, but only
/// when *every* non-blank line carries one — so genuine source (no prefixes)
/// and mixed content are left untouched.
fn strip_line_numbers(body: &str) -> String {
    let lines: Vec<&str> = body.split('\n').collect();
    let mut any_numbered = false;
    for line in &lines {
        if line.trim().is_empty() {
            continue;
        }
        if line_number_prefix_len(line).is_none() {
            return body.to_string();
        }
        any_numbered = true;
    }
    if !any_numbered {
        return body.to_string();
    }
    lines
        .iter()
        .map(|line| match line_number_prefix_len(line) {
            Some(n) => &line[n..],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Byte length of a leading `\s*\d+[\t→]` line-number prefix, if present.
fn line_number_prefix_len(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] == b' ' {
        i += 1;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    if line[i..].starts_with('\t') {
        return Some(i + 1);
    }
    if line[i..].starts_with('→') {
        return Some(i + '→'.len_utf8());
    }
    None
}

#[cfg(test)]
mod tests;
