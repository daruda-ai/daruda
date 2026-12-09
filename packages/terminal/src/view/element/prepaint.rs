use super::super::box_drawing::{
    block_glyph_for_char, box_drawing_mask, box_drawing_quads_for_char, line_has_box_drawing,
    powerline_for_char,
};
use super::super::overlay::{
    flash_overlay_if_active, grid_row_to_screen_row, screen_row_to_visible,
};
use super::super::selection::{ByteSelection, block_selection_quads};
use super::super::state::MouseDragState;
use super::super::style::{
    CELL_STYLE_FLAG_BOLD, CELL_STYLE_FLAG_FAINT, CELL_STYLE_FLAG_ITALIC,
    CELL_STYLE_FLAG_STRIKETHROUGH, CELL_STYLE_FLAG_UNDERLINE, TextRunKey, color_for_key,
    cursor_color_for_background, hsla_from_rgb,
};
use super::super::text_metrics::{
    cursor_width_for_col, cursor_x_for_col, grid_right_x, shaped_pixel_range_for_cols,
};
use super::{TerminalPrepaintState, TerminalTextElement};
use crate::ux::theme;
use crate::ux::theme::dim_toward_gray;
use gpui::{App, Bounds, Font, Hsla, PaintQuad, Pixels, ShapedLine, Window, fill, point, px, size};

/// The font and cell metrics one prepaint pass shapes and positions with,
/// read once so every section measures against the same numbers.
pub(super) struct PrepaintMetrics {
    /// The view's font; its hash keys the shaped-line cache.
    pub(super) font: Font,
    pub(super) font_size: Pixels,
    /// The paint-scope text style's font, used by every fallback `TextRun`.
    pub(super) run_font: Font,
    /// The dimmed default foreground.
    pub(super) run_color: Hsla,
    pub(super) dim_amount: f32,
    pub(super) cell_width: f32,
    pub(super) line_height: Pixels,
}

/// The view's selection as this frame reads it, with its anchors already
/// resolved against the live session.
struct SelectionSnapshot {
    selection: ByteSelection,
    /// `(screen_row, byte)` endpoints; `None` when an anchor left the buffer.
    resolved: Option<((u32, usize), (u32, usize))>,
    /// Screen row of the viewport's first line.
    vp_offset: u32,
}

/// The IME preedit as this frame reads it, with the grid cursor it is
/// composed at.
pub(super) struct PreeditSnapshot {
    pub(super) text: gpui::SharedString,
    /// `(col, grid_row)` of the live-grid cursor.
    pub(super) cursor: Option<(u16, u16)>,
}

impl TerminalTextElement {
    pub(super) fn do_prepaint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> TerminalPrepaintState {
        let m = self.prepaint_metrics(window, cx);
        let line_height = m.line_height;
        let cell_width_f = m.cell_width;

        // Apply the terminal-pane inset once: `full_bounds` is the whole
        // pane (only the background base fill uses it, so the margin keeps
        // the terminal background color); `bounds` is shadowed with the
        // inset content rectangle so every glyph, cursor, selection,
        // overlay, and grid-anchored quad below paints at the inset origin.
        // Mouse↔cell and resize subtract the same inset (single source:
        // `state.inset_*`).
        let (inset_x, inset_y) = self.view.read(cx).inset();
        let full_bounds = bounds;
        let bounds = super::super::layout::content_bounds(full_bounds, inset_x, inset_y);

        self.shape_viewport_lines(&m, window, cx);

        let (default_bg, shaped_lines, selection, preedit) = {
            let view = self.view.read(cx);
            // Resolve scrollback/viewport anchors against the live session
            // once — the closure below treats the selection as already
            // projected to current-frame `(screen_row, byte)` pairs.
            let resolved = view.state.selection.and_then(|sel| {
                let (start, end) = sel.normalized(&view.session)?;
                let s = start.resolve(&view.session)?;
                let e = end.resolve(&view.session)?;
                Some((s, e))
            });
            let vp_offset = view.session.viewport_row_offset();
            let cursor = view.session.cursor_position();
            (
                view.session.default_background(),
                view.line_layouts
                    .iter()
                    .map(|line| line.clone().unwrap_or_default())
                    .collect::<Vec<_>>(),
                view.state.selection.map(|selection| SelectionSnapshot {
                    selection,
                    resolved,
                    vp_offset,
                }),
                view.state
                    .marked_text
                    .clone()
                    .map(|text| PreeditSnapshot { text, cursor }),
            )
        };

        let background_quads = self.build_background_quads(
            full_bounds,
            line_height,
            cell_width_f,
            default_bg,
            m.dim_amount,
            cx,
        );

        let (marked_text, marked_text_background, preedit_post_shift) = preedit
            .and_then(|preedit| self.build_marked_text(preedit, bounds, default_bg, &m, window, cx))
            .map(|(text, bg, shift)| (Some(text), Some(bg), shift))
            .unwrap_or((None, None, None));

        let cols = { self.view.read(cx).session.cols() };
        let grid_right = grid_right_x(bounds.left(), cell_width_f, cols);

        let selection_quads = selection
            .map(|snapshot| {
                self.build_selection_quads(snapshot, &shaped_lines, grid_right, bounds, &m, cx)
            })
            .unwrap_or_default();

        let box_drawing_quads = self.build_box_drawing_quads(&shaped_lines, bounds, &m, cx);

        let cursor = self.build_cursor(&shaped_lines, bounds, &m, window, cx);

        let flash = self.view.read(cx).state.flash;
        // Flash overlays cover the full pane (incl. the inset margin) to match
        // the background fill — a visual bell that stopped short of the edge
        // by `inset` px would read as a seam.
        let bell_flash =
            flash_overlay_if_active(flash.bell, || fill(full_bounds, theme::BELL_FLASH_OVERLAY));

        let prompt_jump_flash = flash_overlay_if_active(flash.prompt_jump, || {
            let stripe = Bounds::new(
                full_bounds.origin,
                gpui::size(
                    full_bounds.size.width,
                    px(theme::PROMPT_JUMP_FLASH_STRIPE_H),
                ),
            );
            fill(stripe, theme::PROMPT_JUMP_FLASH_STRIPE)
        });

        let scrollbar = self.build_scrollbar(full_bounds, cx);

        let search_quads = self.build_search_quads(bounds, line_height, &shaped_lines, cx);
        let prompt_marks = self.build_prompt_marks(bounds, line_height, cx);
        let hover_underline =
            self.build_hover_underline(bounds, line_height, &shaped_lines, m.run_color, cx);
        let search_scrollbar_ticks = self.build_search_scrollbar_ticks(bounds, cx);
        let (annotation_quads, annotation_text_lines) = self.build_annotation_quads(
            bounds,
            line_height,
            cell_width_f,
            &shaped_lines,
            window,
            &m.run_font,
            m.font_size,
            cx,
        );

        TerminalPrepaintState {
            line_height,
            shaped_lines,
            background_quads,
            selection_quads,
            box_drawing_quads,
            marked_text,
            marked_text_background,
            preedit_post_shift,
            cursor,
            scrollbar,
            bell_flash,
            prompt_jump_flash,
            hover_underline,
            prompt_marks,
            search_quads,
            search_scrollbar_ticks,
            annotation_quads,
            annotation_text_lines,
        }
    }

    /// Read the font and cell metrics this pass shapes with. The paint-scope
    /// `window.text_style()` is valid here, inside the paint walk.
    fn prepaint_metrics(&self, window: &mut Window, cx: &mut App) -> PrepaintMetrics {
        let (font, font_size_pt, h_spacing, v_spacing, default_fg, dim_amount, layout) = {
            let v = self.view.read(cx);
            let layout = v.cell_layout(window);
            (
                v.state.font.clone(),
                v.state.font_size,
                v.state.horizontal_spacing,
                v.state.vertical_spacing,
                v.session.default_foreground(),
                v.state.dim_amount,
                layout,
            )
        };
        let font_size = px(font_size_pt);

        let mut style = window.text_style();
        style.font_family = font.family.clone();
        style.font_features = crate::default_terminal_font_features();
        style.font_fallbacks = font.fallbacks.clone();
        style.font_size = font_size.into();
        // Dim the default foreground here so every fallback TextRun (gaps
        // between style runs, blank lines) and overlay derived from
        // `run_color` (preedit, hover underline) inherits the dim.
        style.color = dim_toward_gray(hsla_from_rgb(default_fg), dim_amount);

        let run_font = style.font();
        let run_color = style.color;

        let layout = layout.unwrap_or(super::super::layout::TerminalLayout {
            cell_width: 8.0 * h_spacing,
            line_height: f32::from(font_size) * 1.25 * v_spacing,
        });

        PrepaintMetrics {
            font,
            font_size,
            run_font,
            run_color,
            dim_amount,
            cell_width: layout.cell_width,
            line_height: px(layout.line_height),
        }
    }

    /// Highlight quads for the selection: the block rectangle for a block
    /// selection, otherwise the selected text of each shaped row.
    fn build_selection_quads(
        &self,
        snapshot: SelectionSnapshot,
        shaped_lines: &[ShapedLine],
        grid_right: Pixels,
        bounds: Bounds<Pixels>,
        m: &PrepaintMetrics,
        cx: &mut App,
    ) -> Vec<PaintQuad> {
        let SelectionSnapshot {
            selection: sel,
            resolved: resolved_selection,
            vp_offset,
        } = snapshot;
        let line_height = m.line_height;
        let base_cell_width = Some(m.cell_width);
        let highlight = theme::TERMINAL_SEARCH_HIGHLIGHT;
        let mut quads: Vec<PaintQuad> = Vec::new();

        if sel.is_block() {
            if let (Some(rect), Some(cell_width)) = (sel.block_rect(), base_cell_width) {
                let vp_rows = { self.view.read(cx).session.rows() as u32 };
                for q in block_selection_quads(
                    rect,
                    f32::from(bounds.left()),
                    f32::from(bounds.top()),
                    cell_width,
                    f32::from(line_height),
                    vp_offset,
                    vp_rows,
                ) {
                    quads.push(fill(
                        Bounds::from_corners(point(px(q.x1), px(q.y1)), point(px(q.x2), px(q.y2))),
                        highlight,
                    ));
                }
            }
            return quads;
        }

        let Some(((start_row, start_byte), (end_row, end_byte))) = resolved_selection else {
            return quads;
        };
        if (start_row, start_byte) == (end_row, end_byte) {
            return quads;
        }

        for (row, line) in shaped_lines.iter().enumerate() {
            let screen_row = vp_offset + row as u32;
            if screen_row < start_row || screen_row > end_row {
                continue;
            }

            let local_start = if screen_row == start_row {
                start_byte
            } else {
                0
            };
            let local_end = if screen_row == end_row {
                end_byte
            } else {
                line.text.len() + 1
            };

            let local_end_text = local_end.min(line.text.len());
            let extends_past_text = local_end > line.text.len();

            let x1 = line.x_for_index(local_start.min(line.text.len()));
            let y1 = bounds.top() + line_height * row as f32;
            let y2 = y1 + line_height;

            if local_start < line.text.len() && local_end_text > local_start {
                let x2 = line.x_for_index(local_end_text);
                quads.push(fill(
                    Bounds::from_corners(
                        point(bounds.left() + x1, y1),
                        point(bounds.left() + x2, y2),
                    ),
                    highlight,
                ));
            }

            if extends_past_text {
                let x_start = line.x_for_index(line.text.len());
                quads.push(fill(
                    Bounds::from_corners(point(bounds.left() + x_start, y1), point(grid_right, y2)),
                    highlight,
                ));
            }
        }

        let content_rows = shaped_lines.len();
        let view = self.view.read(cx);
        let grid_rows = view.session.rows() as usize;
        let end_vp_row = end_row.checked_sub(vp_offset).map(|r| r as usize);
        if let (MouseDragState::TextSelection { row: drag_row }, Some(end_row)) =
            (view.state.mouse_drag, end_vp_row)
            && end_row >= content_rows
            && drag_row >= content_rows
            && content_rows < grid_rows
        {
            for row in content_rows..=drag_row.min(grid_rows - 1) {
                let y1 = bounds.top() + line_height * row as f32;
                let y2 = y1 + line_height;
                quads.push(fill(
                    Bounds::from_corners(point(bounds.left(), y1), point(grid_right, y2)),
                    highlight,
                ));
            }
        }

        quads
    }

    /// Box-drawing, block-element, and powerline glyphs drawn as quads, each
    /// in its cell's style-run color.
    fn build_box_drawing_quads(
        &self,
        shaped_lines: &[ShapedLine],
        bounds: Bounds<Pixels>,
        m: &PrepaintMetrics,
        cx: &mut App,
    ) -> Vec<PaintQuad> {
        let line_height = m.line_height;
        let dim_amount = m.dim_amount;
        let cell_width = m.cell_width;
        use unicode_width::UnicodeWidthChar as _;
        let default_fg = m.run_color;
        let mut quads = Vec::new();

        let view = self.view.read(cx);
        for (row, line) in view.state.viewport_lines.iter().enumerate() {
            if !line_has_box_drawing(line) {
                continue;
            }
            let y = bounds.top() + line_height * row as f32;
            let runs = view
                .state
                .viewport_style_runs
                .get(row)
                .map(|v| v.as_slice());
            let mut run_idx: usize = 0;

            let mut col = 1usize;
            for ch in line.chars() {
                let width = ch.width().unwrap_or(0);
                if width == 0 {
                    continue;
                }

                if box_drawing_mask(ch).is_some()
                    || block_glyph_for_char(ch).is_some()
                    || powerline_for_char(ch).is_some()
                {
                    let fg = runs
                        .and_then(|runs| {
                            while let Some(run) = runs.get(run_idx) {
                                if (col as u16) <= run.end_col {
                                    break;
                                }
                                run_idx = run_idx.saturating_add(1);
                            }
                            runs.get(run_idx).and_then(|run| {
                                (col as u16 >= run.start_col && (col as u16) <= run.end_col)
                                    .then_some(run)
                            })
                        })
                        .map(|run| {
                            let key = TextRunKey {
                                fg: run.fg,
                                flags: run.flags
                                    & (CELL_STYLE_FLAG_FAINT
                                        | CELL_STYLE_FLAG_BOLD
                                        | CELL_STYLE_FLAG_ITALIC
                                        | CELL_STYLE_FLAG_UNDERLINE
                                        | CELL_STYLE_FLAG_STRIKETHROUGH),
                            };
                            color_for_key(key, dim_amount)
                        })
                        .unwrap_or(default_fg);

                    let col_u16 = col as u16;
                    let (x_left, x_right) = shaped_lines
                        .get(row)
                        .zip(Some(line.as_str()))
                        .and_then(|(shaped, text)| {
                            shaped_pixel_range_for_cols(shaped, text, col_u16, col_u16)
                        })
                        .unwrap_or_else(|| {
                            let base = px(cell_width * (col.saturating_sub(1)) as f32);
                            (base, base + px(cell_width))
                        });
                    let x = bounds.left() + x_left;
                    let cell_bounds = Bounds::new(point(x, y), size(x_right - x_left, line_height));
                    quads.extend(box_drawing_quads_for_char(
                        cell_bounds,
                        line_height,
                        cell_width,
                        fg,
                        ch,
                    ));
                }

                col = col.saturating_add(width);
            }
        }

        quads
    }

    /// The cursor quad, when the pane is focused, the cursor is visible and
    /// on the viewport, and neither a preedit nor the search overlay hides it.
    fn build_cursor(
        &self,
        shaped_lines: &[ShapedLine],
        bounds: Bounds<Pixels>,
        m: &PrepaintMetrics,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<PaintQuad> {
        let line_height = m.line_height;
        let cell_width_f = m.cell_width;
        let dim_amount = m.dim_amount;
        {
            let view = self.view.read(cx);
            let focused = view.focus_handle.is_focused(window);
            let has_marked = view.state.marked_text.is_some();
            let cursor_visible = view.session.cursor_visible();
            let search_overlay = view.state.search_overlay;

            if focused && !search_overlay && cursor_visible && !has_marked {
                let style = view
                    .state
                    .default_cursor_shape
                    .resolve(view.session.cursor_style());
                Some((view.session.cursor_position(), style))
            } else {
                None
            }
        }
        .and_then(|(pos, style_code)| {
            let (col, grid_row) = pos?;
            // Map the live-grid cursor row to its viewport row. When the
            // viewport is scrolled into history the cursor is off-screen, so
            // bail rather than paint it over scrollback — the same
            // scroll-offset dispatch as dump_viewport and the prompt/search
            // overlays. `row` below is the 1-indexed viewport row.
            let (background, total_rows, vp_rows, viewport_top) = {
                let v = self.view.read(cx);
                (
                    v.session.default_background(),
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
            let cursor_color = dim_toward_gray(cursor_color_for_background(background), dim_amount);
            let y = bounds.top() + line_height * (row.saturating_sub(1)) as f32;
            let row_index = row.saturating_sub(1) as usize;
            let line = shaped_lines.get(row_index)?;
            let x = cursor_x_for_col(line, col, bounds.left(), cell_width_f);
            let cursor_w = cursor_width_for_col(line, col, cell_width_f);

            let cursor_bounds = match style_code {
                crate::vt_codes::DECSCUSR_BLINK_UNDERLINE
                | crate::vt_codes::DECSCUSR_STEADY_UNDERLINE => {
                    let underline_height = 2.0_f32;
                    Bounds::new(
                        point(x, y + line_height - px(underline_height)),
                        size(px(cursor_w), px(underline_height)),
                    )
                }
                crate::vt_codes::DECSCUSR_BLINK_BAR | crate::vt_codes::DECSCUSR_STEADY_BAR => {
                    Bounds::new(point(x, y), size(px(theme::CURSOR_BAR_W), line_height))
                }
                _ => Bounds::new(point(x, y), size(px(cursor_w), line_height)),
            };

            Some(fill(cursor_bounds, cursor_color))
        })
    }

    /// The scrollbar thumb, when the scrollback outgrows the viewport. Also
    /// records the thumb's bounds on the view for the mouse hit-test.
    fn build_scrollbar(&self, full_bounds: Bounds<Pixels>, cx: &mut App) -> Option<PaintQuad> {
        let (total_rows, viewport_rows, viewport_offset, is_dragging) = {
            let v = self.view.read(cx);
            (
                v.session.total_rows(),
                v.session.rows() as u32,
                v.session.viewport_row_offset(),
                matches!(v.state.mouse_drag, MouseDragState::ScrollbarDrag { .. }),
            )
        };
        let (quad, new_thumb_bounds) = if total_rows > viewport_rows {
            // The scrollbar hugs the full pane edge (NOT the inset content
            // rect) so its painted position matches the mouse hit-test,
            // which measures against `last_bounds` (the full bounds). A
            // 2px scrollbar should also sit flush with the pane edge
            // rather than float `inset_x` px inside it.
            let track_height = f32::from(full_bounds.size.height);
            let metrics = super::super::scrollbar::ScrollbarMetrics::new(
                track_height,
                total_rows,
                viewport_rows,
            );
            let thumb_top = metrics.thumb_top(viewport_offset);

            let thumb_bounds = Bounds::new(
                point(
                    full_bounds.right()
                        - px(theme::TERMINAL_SCROLLBAR_W + theme::TERMINAL_SCROLLBAR_MARGIN),
                    full_bounds.top() + px(thumb_top),
                ),
                size(px(theme::TERMINAL_SCROLLBAR_W), px(metrics.thumb_height)),
            );
            let thumb_color = if is_dragging {
                theme::TERMINAL_SCROLLBAR_THUMB_ACTIVE
            } else {
                theme::TERMINAL_SCROLLBAR_THUMB
            };
            (Some(fill(thumb_bounds, thumb_color)), Some(thumb_bounds))
        } else {
            (None, None)
        };
        self.view.update(cx, |v, _| {
            v.state.scrollbar_thumb_bounds = new_thumb_bounds;
        });
        quad
    }
}
