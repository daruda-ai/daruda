//! Syntax highlighting of diff hunks and file rows into token buckets.
//!
//! Parses each hunk/file text with tree-sitter in one pass so multi-line tokens
//! survive the later split into per-line spans. Capture names map through the
//! configured syntax palette, with unknown names falling back to Daruda tokens.
//! Background-executor safe: buckets, not colours, so no theme is read.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use tree_sitter_highlight::{Highlight, HighlightConfiguration, HighlightEvent, Highlighter};

use daruda_content::diff::{DiffHunk, DiffLine, HighlightedSpan, VisualRow};
use daruda_content::syntax::{SyntaxBucket, bucket_for_capture};

/// Capture names recognised by bundled queries. Duplicated because
/// `gpui_component::highlighter::HIGHLIGHT_NAMES` is not public.
const HIGHLIGHT_NAMES: [&str; 40] = [
    "attribute",
    "boolean",
    "comment",
    "comment.doc",
    "constant",
    "constructor",
    "embedded",
    "emphasis",
    "emphasis.strong",
    "enum",
    "function",
    "hint",
    "keyword",
    "label",
    "link_text",
    "link_uri",
    "number",
    "operator",
    "predictive",
    "preproc",
    "primary",
    "property",
    "punctuation",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.list_marker",
    "punctuation.special",
    "string",
    "string.escape",
    "string.regex",
    "string.special",
    "string.special.symbol",
    "tag",
    "tag.doctype",
    "text.literal",
    "title",
    "type",
    "variable",
    "variable.special",
    "variant",
];

// ----------------------------------------------------------------
// Public API
// ----------------------------------------------------------------

/// Apply syntax highlighting to all lines in `hunks` in-place.
/// `ext` is the file extension (e.g. `"rs"`, `"py"`) used to select the
/// language. Each hunk is highlighted independently (its display lines
/// joined and parsed together). Unknown extensions leave lines un-highlighted.
/// How the caller named the language to highlight.
///
/// The two are different vocabularies and resolve through different tables, so
/// they are separate variants rather than one `&str`: passing a fence's info
/// string to the extension resolver is what left ```` ```rust ```` (and
/// `python`, `javascript`, …) un-highlighted while the handful of tokens that
/// happen to equal their extension (`bash`, `java`, `go`) worked.
#[derive(Clone, Copy, Debug)]
pub enum LanguageHint<'a> {
    /// A file's extension, without the dot — `rs`, `md`.
    Extension(&'a str),
    /// A fenced code block's info string — `rust`, `jsx`.
    FenceToken(&'a str),
}

pub fn highlight_hunks(hunks: &mut [DiffHunk], lang: LanguageHint<'_>) {
    let Some(config) = build_config(lang) else {
        return;
    };

    for hunk in hunks.iter_mut() {
        // Collect the display-line contents and remember their index in
        // `hunk.lines` so the spans can be written back.
        let mut indices = Vec::new();
        let mut contents = Vec::new();
        for (idx, line) in hunk.lines.iter().enumerate() {
            let content = match line {
                DiffLine::Context { content, .. }
                | DiffLine::Added { content, .. }
                | DiffLine::Removed { content, .. } => content.as_str(),
                DiffLine::NoNewline => continue,
            };
            indices.push(idx);
            contents.push(content);
        }

        let per_line = highlight_lines(&config, &contents);
        for (n, spans) in per_line.into_iter().enumerate() {
            if spans.is_empty() {
                continue;
            }
            match &mut hunk.lines[indices[n]] {
                DiffLine::Context { spans: s, .. }
                | DiffLine::Added { spans: s, .. }
                | DiffLine::Removed { spans: s, .. } => *s = spans,
                DiffLine::NoNewline => {}
            }
        }
    }
}

/// Apply syntax highlighting to a flat list of raw `VisualRow`s in-place.
/// All rows are parsed as a single document so multi-line tokens are
/// coloured correctly throughout the file. Unknown extensions leave rows
/// un-highlighted.
pub fn highlight_raw_rows(rows: &mut [VisualRow], lang: LanguageHint<'_>) {
    let Some(config) = build_config(lang) else {
        return;
    };

    let contents: Vec<&str> = rows.iter().map(|r| r.content.as_str()).collect();
    let per_line = highlight_lines(&config, &contents);
    for (i, spans) in per_line.into_iter().enumerate() {
        if !spans.is_empty() {
            rows[i].spans = spans;
        }
    }
}

// ----------------------------------------------------------------
// Internal
// ----------------------------------------------------------------

/// Compiled highlight configurations by canonical language name, for the
/// lifetime of the process.
///
/// `HighlightConfiguration::new` compiles the language's highlights, injections
/// and locals queries — the expensive part of highlighting, and immutable once
/// `configure`d, so it is built once and shared. Keyed by the *resolved*
/// `LanguageConfig::name`, not the caller's spelling: fence tokens are
/// arbitrary user text, so keying by the input would let a document mint an
/// unbounded number of entries, each paying its own compile.
static CONFIG_CACHE: LazyLock<Mutex<HashMap<String, Arc<HighlightConfiguration>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The configured tree-sitter highlight configuration for `hint`, compiling it
/// on first use. Returns `None` for unknown languages or invalid queries — the
/// caller then leaves the text un-highlighted (the renderer uses the row's
/// default colour) instead of emitting a default-coloured span per line.
///
/// A concurrent miss may compile twice rather than hold the lock across the
/// compile; the first insert wins and later compilers adopt it, so every
/// caller shares one config per language.
fn build_config(hint: LanguageHint<'_>) -> Option<Arc<HighlightConfiguration>> {
    let lang = match hint {
        LanguageHint::Extension(ext) => daruda_core::language::from_extension(ext)
            .and_then(crate::highlighter::highlightable_config)?,
        // A fence info string has no single vocabulary — `rust` and `rs`,
        // `bash` and `zsh` all appear in real documents. The registry answers
        // language names plus the short forms it knows; the extension table
        // covers the rest (`jsx`, `zsh`, `patch`, `hpp`).
        LanguageHint::FenceToken(token) => crate::highlighter::highlightable_config(token)
            .or_else(|| {
                daruda_core::language::from_extension(token)
                    .and_then(crate::highlighter::highlightable_config)
            })?,
    };
    if let Some(hit) = CONFIG_CACHE.lock().unwrap().get(lang.name.as_ref()) {
        return Some(hit.clone());
    }
    let mut config = HighlightConfiguration::new(
        lang.language.clone()?,
        lang.name.to_string(),
        lang.highlights.as_ref(),
        lang.injections.as_ref(),
        lang.locals.as_ref(),
    )
    .ok()?;
    config.configure(&HIGHLIGHT_NAMES);
    let config = CONFIG_CACHE
        .lock()
        .unwrap()
        .entry(lang.name.to_string())
        .or_insert_with(|| Arc::new(config))
        .clone();
    Some(config)
}

/// Highlight `contents` (one entry per line) as a single joined document
/// and return the per-line spans. Every line is fully covered: bytes not
/// inside a recognised capture get the default bucket, so every token
/// carries an explicit one.
fn highlight_lines(
    config: &HighlightConfiguration,
    contents: &[&str],
) -> Vec<Vec<HighlightedSpan>> {
    let mut out = vec![Vec::new(); contents.len()];
    if contents.is_empty() {
        return out;
    }

    // Join into one source, recording each line's byte range.
    let mut src = String::new();
    let mut line_ranges = Vec::with_capacity(contents.len());
    for (i, content) in contents.iter().enumerate() {
        let start = src.len();
        src.push_str(content);
        line_ranges.push(start..src.len());
        if i + 1 < contents.len() {
            src.push('\n');
        }
    }

    let mut highlighter = Highlighter::new();
    let Ok(events) = highlighter.highlight(config, src.as_bytes(), None, None, |_| None) else {
        return out;
    };

    // Flatten the event stream into contiguous bucketed byte ranges. The
    // active capture is the top of the start/end stack; `Source` events
    // cover the whole text, so uncaptured gaps fall through to the default
    // bucket.
    let mut stack: Vec<usize> = Vec::new();
    let mut ranges: Vec<(usize, usize, SyntaxBucket)> = Vec::new();
    for event in events {
        let Ok(event) = event else {
            return out;
        };
        match event {
            HighlightEvent::HighlightStart(Highlight(idx)) => stack.push(idx),
            HighlightEvent::HighlightEnd => {
                stack.pop();
            }
            HighlightEvent::Source { start, end } => {
                if start >= end {
                    continue;
                }
                let bucket = stack
                    .last()
                    .and_then(|&idx| HIGHLIGHT_NAMES.get(idx))
                    .map(|name| bucket_for_capture(name))
                    .unwrap_or(SyntaxBucket::Default);
                ranges.push((start, end, bucket));
            }
        }
    }

    // Split coloured ranges back into per-line spans, clipping at line
    // boundaries (the joining `\n` bytes sit between ranges and are dropped).
    for (li, lr) in line_ranges.iter().enumerate() {
        let mut spans: Vec<HighlightedSpan> = Vec::new();
        for &(start, end, bucket) in &ranges {
            let clip_start = start.max(lr.start);
            let clip_end = end.min(lr.end);
            if clip_start >= clip_end {
                continue;
            }
            let text = &src[clip_start..clip_end];
            match spans.last_mut() {
                Some(last) if last.bucket == Some(bucket) => last.text.push_str(text),
                _ => spans.push(HighlightedSpan {
                    text: text.to_owned(),
                    bucket: Some(bucket),
                }),
            }
        }
        if !spans.is_empty() {
            out[li] = spans;
        }
    }

    out
}

// ----------------------------------------------------------------
// Tests
// ----------------------------------------------------------------

#[cfg(test)]
mod tests;
