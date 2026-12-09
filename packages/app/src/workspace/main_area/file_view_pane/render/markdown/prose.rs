//! Pure compilation of Markdown inline spans into shaped-text parts.
//!
//! Also the home of [`is_openable_markdown_url`], the host's link policy: the
//! compiler is where a link becomes a clickable range *and* a coloured run, so
//! deciding here is what keeps those two from disagreeing.

use std::ops::Range;

use crate::workspace::main_area::file_view_pane::markdown_viewer::MdSpan;

/// Whether this host will actually open `url` when the link is clicked.
///
/// The one place that decision is made. It feeds both the clickable range
/// *and* the link colouring, because the two disagreeing is what produces a
/// false affordance: `underline` is off by design (DESIGN.md), so colour is
/// the only cue a span is a link, and colouring one that cannot be opened
/// promises a click that does nothing.
///
/// Relative links (`[`CLAUDE.md`](./CLAUDE.md)`, the common form in this
/// repo's own docs) are therefore rendered as ordinary prose. Resolving them
/// against the viewed file and opening them in the file viewer would be the
/// better answer, but that is a feature, not a rendering rule.
pub(super) fn is_openable_markdown_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "mailto"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub strikethrough: bool,
    pub footnote: bool,
    pub html: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StyleRun {
    pub range: Range<usize>,
    pub style: InlineStyle,
}

#[derive(Debug, Default)]
pub(super) struct CompiledText {
    pub text: String,
    pub style_runs: Vec<StyleRun>,
    pub link_ranges: Vec<Range<usize>>,
    pub link_urls: Vec<String>,
}

pub(super) struct InlineImage<'a> {
    pub alt: &'a str,
    /// Slot in the pane's GPU image table (see `file_view_pane/images.rs`).
    pub slot: u32,
    pub link_url: Option<&'a str>,
}

pub(super) enum ProsePart<'a> {
    Text(CompiledText),
    Image(InlineImage<'a>),
}

#[derive(Clone, Copy, Default)]
struct ActiveStyle<'a> {
    inline: InlineStyle,
    link: Option<(usize, &'a str)>,
}

#[derive(Default)]
struct Compiler<'a> {
    parts: Vec<ProsePart<'a>>,
    pending: CompiledText,
    next_link_id: usize,
    last_link_id: Option<usize>,
}

impl<'a> Compiler<'a> {
    fn compile(mut self, spans: &'a [MdSpan]) -> Vec<ProsePart<'a>> {
        self.walk(spans, ActiveStyle::default());
        self.flush_text();
        self.parts
    }

    fn walk(&mut self, spans: &'a [MdSpan], active: ActiveStyle<'a>) {
        for span in spans {
            match span {
                MdSpan::Text(text) => self.append(text, active),
                MdSpan::Bold(children) => {
                    let mut nested = active;
                    nested.inline.bold = true;
                    self.walk(children, nested);
                }
                MdSpan::Italic(children) => {
                    let mut nested = active;
                    nested.inline.italic = true;
                    self.walk(children, nested);
                }
                MdSpan::Code(code) => {
                    let mut nested = active;
                    nested.inline.code = true;
                    self.append(code, nested);
                }
                MdSpan::Link { children, url } => {
                    let mut nested = active;
                    // A link this host cannot open carries neither the colour
                    // nor the click — see [`is_openable_markdown_url`]. Its
                    // children still render, as the plain text they are.
                    if is_openable_markdown_url(url) {
                        nested.inline.link = true;
                        nested.link = Some((self.next_link_id, url));
                        self.next_link_id += 1;
                    }
                    self.walk(children, nested);
                }
                MdSpan::Strikethrough(children) => {
                    let mut nested = active;
                    nested.inline.strikethrough = true;
                    self.walk(children, nested);
                }
                MdSpan::SoftBreak => self.append(" ", active),
                MdSpan::HardBreak => self.append("\n", active),
                MdSpan::ParagraphBreak => {
                    // `render_md_prose` splits the run here, so reaching this is
                    // a bug. The assert is debug-only, so release still needs a
                    // separator — without one the two paragraphs' words jam
                    // together.
                    debug_assert!(false, "paragraph breaks must be split before compile_prose");
                    self.append("\n", active);
                }
                MdSpan::Footnote(label) => {
                    let mut nested = active;
                    nested.inline.footnote = true;
                    self.append(&format!("[^{label}]"), nested);
                }
                MdSpan::Html(html) => {
                    let mut nested = active;
                    nested.inline.html = true;
                    self.append(html, nested);
                }
                MdSpan::Image { url, alt, slot } => {
                    self.flush_text();
                    self.parts.push(ProsePart::Image(InlineImage {
                        alt: if alt.is_empty() { url } else { alt },
                        slot: *slot,
                        link_url: active.link.map(|(_, url)| url),
                    }));
                }
            }
        }
    }

    fn append(&mut self, text: &str, active: ActiveStyle<'a>) {
        if text.is_empty() {
            return;
        }

        let start = self.pending.text.len();
        self.pending.text.push_str(text);
        let end = self.pending.text.len();

        if let Some(last) = self.pending.style_runs.last_mut()
            && last.range.end == start
            && last.style == active.inline
        {
            last.range.end = end;
        } else {
            self.pending.style_runs.push(StyleRun {
                range: start..end,
                style: active.inline,
            });
        }

        if let Some((link_id, url)) = active.link {
            let extends_last_link = self
                .pending
                .link_ranges
                .last()
                .zip(self.pending.link_urls.last())
                .is_some_and(|(range, last_url)| {
                    range.end == start && last_url == url && self.last_link_id == Some(link_id)
                });
            if extends_last_link {
                self.pending.link_ranges.last_mut().unwrap().end = end;
            } else {
                self.pending.link_ranges.push(start..end);
                self.pending.link_urls.push(url.to_owned());
            }
            self.last_link_id = Some(link_id);
        } else {
            self.last_link_id = None;
        }
    }

    fn flush_text(&mut self) {
        if self.pending.text.is_empty() {
            return;
        }
        self.parts
            .push(ProsePart::Text(std::mem::take(&mut self.pending)));
        self.last_link_id = None;
    }
}

pub(super) fn compile_prose(spans: &[MdSpan]) -> Vec<ProsePart<'_>> {
    Compiler::default().compile(spans)
}

#[cfg(test)]
mod tests;
