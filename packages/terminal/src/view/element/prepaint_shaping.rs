//! Text shaping for `TerminalTextElement::do_prepaint`: the per-row
//! `ShapedLine` cache and the IME preedit overlay.
//!
//! Both shape with the metrics `do_prepaint` read inside the paint walk
//! (`PrepaintMetrics`), never with `window.text_style()` here.

use ghostty_vt::{Rgb, StyleRun};
use gpui::{
    App, Bounds, Font, Hsla, PaintQuad, Pixels, Point, ShapedLine, SharedString, TextRun,
    UnderlineStyle, Window, fill, point, px, rgba, size,
};

use super::super::overlay::{grid_row_to_screen_row, screen_row_to_visible};
use super::super::style::{
    CELL_STYLE_FLAG_BOLD, CELL_STYLE_FLAG_FAINT, CELL_STYLE_FLAG_ITALIC,
    CELL_STYLE_FLAG_STRIKETHROUGH, CELL_STYLE_FLAG_UNDERLINE, TextRunKey, text_run_for_key,
};
use super::super::text_metrics::{
    byte_index_for_column_in_line, cell_left_x_for_col, shaped_pixel_range_for_cols,
};
use super::prepaint::PrepaintMetrics;
use super::{PreeditPostShift, TerminalTextElement};
use crate::ux::theme;

/// A shaped preedit with its origin, the background behind it, and the
/// post-caret text it pushes right.
type MarkedText = (
    (ShapedLine, Point<Pixels>),
    PaintQuad,
    Option<PreeditPostShift>,
);

impl TerminalTextElement {
    /// Refresh the view's per-row `ShapedLine` cache, reshaping only rows
    /// whose text changed. A metrics or dim change drops the whole cache.
    pub(super) fn shape_viewport_lines(
        &self,
        m: &PrepaintMetrics,
        window: &mut Window,
        cx: &mut App,
    ) {
        let font = &m.font;
        let font_size = m.font_size;
        let line_height = m.line_height;
        let cell_width_f = m.cell_width;
        let dim_amount = m.dim_amount;
        let cell_width = Some(px(cell_width_f));
        self.view.update(cx, |view, _cx| {
            if view.state.viewport_lines.is_empty() {
                view.line_layouts.clear();
                view.line_layout_key = None;
                return;
            }

            // Fold `dim_amount` into the font-hash axis: shaped lines bake
            // their text color, so a dim change must invalidate the cache
            // (otherwise `.cached()` would show stale full-color glyphs).
            let cache_key = (
                font_size,
                line_height,
                px(cell_width_f),
                super::super::font_hash(font) ^ u64::from(dim_amount.to_bits()),
            );
            if view.line_layout_key != Some(cache_key)
                || view.line_layouts.len() != view.state.viewport_lines.len()
            {
                view.line_layout_key = Some(cache_key);
                view.line_layouts = vec![None; view.state.viewport_lines.len()];
            }

            for (idx, line) in view.state.viewport_lines.iter().enumerate() {
                let Some(slot) = view.line_layouts.get_mut(idx) else {
                    continue;
                };

                if let Some(existing) = slot.as_ref()
                    && existing.text.as_str() == line.as_str()
                {
                    continue;
                }

                let text = SharedString::from(line.clone());
                let runs = text_runs_for_line(
                    &text,
                    view.state.viewport_style_runs.get(idx),
                    &m.run_font,
                    m.run_color,
                    dim_amount,
                );

                // A row with any 2-cell glyph (CJK / emoji) is shaped with
                // `force_width = None` so the glyph keeps the font's natural
                // advance. Passing `Some(cell_width)` would route it through
                // GPUI's `apply_force_width_to_layout`, which advances exactly
                // one cell per glyph (`glyph_pos += 1`) and so collapses a
                // 2-cell glyph into a single cell, overlapping the next one.
                // Natural advance keeps CJK legible; the cost is the row being
                // shorter than `cols * cell_width` (its line-level background
                // can render narrower than the two-cell convention), and
                // column-anchored overlays drift — recovered via
                // `text_metrics::shaped_pixel_range_for_cols`. Deliberate
                // trade-off; do not flip to `Some` without making the shaper
                // snap width-aware (advance 2 cells per wide glyph).
                let force_width = cell_width.and_then(|cell_width| {
                    use unicode_width::UnicodeWidthChar as _;
                    let has_wide = text.as_str().chars().any(|ch| ch.width().unwrap_or(0) > 1);
                    (!has_wide).then_some(cell_width)
                });
                let shaped = window
                    .text_system()
                    .shape_line(text, font_size, &runs, force_width);
                *slot = Some(shaped);
            }
        });
    }

    /// Shape the IME preedit at the cursor, with the background behind it
    /// and the shifted post-caret text. `None` when the preedit is empty or
    /// the cursor is off the viewport.
    // ALLOW: each input is a distinct value of this frame's snapshot;
    // bundling them would only rename the call.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_marked_text(
        &self,
        text: SharedString,
        cursor_position: Option<(u16, u16)>,
        bounds: Bounds<Pixels>,
        default_bg: Rgb,
        m: &PrepaintMetrics,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<MarkedText> {
        let font_size = m.font_size;
        let line_height = m.line_height;
        let cell_width_f = m.cell_width;
        let run_font = &m.run_font;
        let run_color = m.run_color;
        if text.is_empty() {
            return None;
        }
        let (col, grid_row) = cursor_position?;
        // Same scroll-offset dispatch as the cursor: map the live-grid
        // cursor row to its viewport row, skipping the preedit overlay
        // when the cursor has scrolled into history. `row` below is the
        // 1-indexed viewport row used by cell_left_x_for_col / row_index.
        let (total_rows, vp_rows, viewport_top) = {
            let v = self.view.read(cx);
            (
                v.session.total_rows(),
                v.session.rows() as u32,
                v.session.viewport_row_offset(),
            )
        };
        let visible_row = screen_row_to_visible(
            grid_row_to_screen_row(grid_row, total_rows, vp_rows)?,
            viewport_top,
            vp_rows,
        )?;
        let row = (visible_row as u16).saturating_add(1);
        let cell_width = cell_width_f;

        let (origin_x, origin_y) = {
            let view = self.view.read(cx);
            let origin_x =
                cell_left_x_for_col(&view.line_layouts, col, row, cell_width, bounds.left());
            let origin_y = bounds.top() + line_height * (row.saturating_sub(1)) as f32;
            (origin_x, origin_y)
        };
        let origin = point(origin_x, origin_y);

        let run = TextRun {
            len: text.len(),
            font: run_font.clone(),
            color: run_color,
            background_color: None,
            underline: Some(UnderlineStyle {
                color: Some(run_color),
                thickness: px(theme::TERMINAL_UNDERLINE_THICKNESS),
                wavy: false,
            }),
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(text.clone(), font_size, &[run], None);

        let bg = default_bg;

        let cell_len = {
            let advance = f32::from(shaped.width) / cell_width;
            (advance.ceil() as usize).max(1)
        };

        let bg_width = {
            let view = self.view.read(cx);
            let row_index = row.saturating_sub(1) as usize;
            let initial_end = col.saturating_add(cell_len as u16).saturating_sub(1);
            let max_end = initial_end.saturating_add(4);
            let underlying_span = view
                .line_layouts
                .get(row_index)
                .and_then(|l| l.as_ref())
                .zip(view.state.viewport_lines.get(row_index))
                .and_then(|(shaped, line_text)| {
                    let mut end = initial_end;
                    loop {
                        if let Some(range) =
                            shaped_pixel_range_for_cols(shaped, line_text, col, end)
                        {
                            return Some(range);
                        }
                        if end >= max_end {
                            return None;
                        }
                        end = end.saturating_add(1);
                    }
                })
                .map(|(x_start, x_end)| x_end - x_start);

            let grid = px(cell_width * cell_len as f32);
            let mut bg = shaped.width.max(grid);
            if let Some(u) = underlying_span {
                bg = bg.max(u);
            }
            bg
        };

        let marked_text_background = fill(
            Bounds::new(origin, size(bg_width, line_height)),
            rgba((u32::from(bg.r) << 24) | (u32::from(bg.g) << 16) | (u32::from(bg.b) << 8) | 0xFF),
        );

        let preedit_shift = shaped.width;
        let post_shift = {
            let view = self.view.read(cx);
            let row_index = row.saturating_sub(1) as usize;
            view.state
                .viewport_lines
                .get(row_index)
                .and_then(|line_text| {
                    let split_byte = byte_index_for_column_in_line(line_text, col);
                    let post_text = line_text[split_byte..].trim_end_matches(' ');
                    if post_text.is_empty() {
                        return None;
                    }
                    let post_run = TextRun {
                        len: post_text.len(),
                        font: run_font.clone(),
                        color: run_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let force_post = {
                        use unicode_width::UnicodeWidthChar as _;
                        let has_wide = post_text.chars().any(|ch| ch.width().unwrap_or(0) > 1);
                        (!has_wide).then_some(px(cell_width))
                    };
                    let post_shape = window.text_system().shape_line(
                        post_text.to_string().into(),
                        font_size,
                        &[post_run],
                        force_post,
                    );
                    let erase = fill(
                        Bounds::new(origin, size(bounds.right() - origin.x, line_height)),
                        rgba(
                            (u32::from(default_bg.r) << 24)
                                | (u32::from(default_bg.g) << 16)
                                | (u32::from(default_bg.b) << 8)
                                | 0xFF,
                        ),
                    );
                    Some(PreeditPostShift {
                        erase,
                        post_shape,
                        post_origin: point(origin.x + preedit_shift, origin.y),
                    })
                })
        };

        Some(((shaped, origin), marked_text_background, post_shift))
    }
}

/// The `TextRun`s that color one viewport row: one per style run, with the
/// default foreground filling the gaps between them and after the last.
fn text_runs_for_line(
    text: &SharedString,
    style_runs: Option<&Vec<StyleRun>>,
    run_font: &Font,
    run_color: Hsla,
    dim_amount: f32,
) -> Vec<TextRun> {
    let mut runs: Vec<TextRun> = Vec::new();

    if let Some(style_runs) = style_runs
        && !style_runs.is_empty()
    {
        let mut byte_pos = 0usize;
        for style in style_runs.iter() {
            let key = TextRunKey {
                fg: style.fg,
                flags: style.flags
                    & (CELL_STYLE_FLAG_BOLD
                        | CELL_STYLE_FLAG_ITALIC
                        | CELL_STYLE_FLAG_UNDERLINE
                        | CELL_STYLE_FLAG_FAINT
                        | CELL_STYLE_FLAG_STRIKETHROUGH),
            };

            let start =
                byte_index_for_column_in_line(text.as_str(), style.start_col).min(text.len());
            let end = byte_index_for_column_in_line(text.as_str(), style.end_col.saturating_add(1))
                .min(text.len());

            if start > byte_pos {
                runs.push(TextRun {
                    len: start.saturating_sub(byte_pos),
                    font: run_font.clone(),
                    color: run_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
                byte_pos = start;
            }

            if end > start {
                runs.push(text_run_for_key(
                    run_font,
                    key,
                    end.saturating_sub(start),
                    dim_amount,
                ));
                byte_pos = end;
            }
        }

        if byte_pos < text.len() {
            runs.push(TextRun {
                len: text.len().saturating_sub(byte_pos),
                font: run_font.clone(),
                color: run_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }
    }

    if runs.is_empty() {
        runs.push(TextRun {
            len: text.len(),
            font: run_font.clone(),
            color: run_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }

    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row without style runs is one default-colored run over the whole
    /// text, so every byte is shaped.
    #[test]
    fn an_unstyled_row_is_one_run_over_its_text() {
        let text = SharedString::from("hello");
        let runs = text_runs_for_line(&text, None, &Font::default(), Hsla::default(), 0.0);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].len, text.len());
    }
}
