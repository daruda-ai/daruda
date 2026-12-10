//! Whether the Pull requests page shows its list and an open detail side by
//! side, or one at a time. Side by side keeps the list's search, selection
//! and place while pull requests open one after another.

use crate::ui::theme;

/// What the page draws for the width between the docks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum PageLayout {
    /// No detail is open.
    List,
    /// A detail is open and the width holds only it.
    Detail,
    /// A detail is open beside the list.
    Split,
}

/// Whether the list sits beside an open detail where the width allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::workspace) enum ListColumn {
    #[default]
    Beside,
    /// The person chose to see the detail alone.
    Hidden,
}

/// The list column's width for `content`: the `preferred` width, narrowed
/// while the window cannot hold it beside the narrowest detail. Narrowing
/// is for this frame only; the preference stays.
pub(in crate::workspace) fn list_width(content: f32, preferred: f32) -> f32 {
    let room = (content - theme::PR_SPLIT_DETAIL_MIN_W).max(theme::PR_SPLIT_LIST_MIN_W);
    preferred.clamp(theme::PR_SPLIT_LIST_MIN_W, room)
}

impl PageLayout {
    /// Whether `content`, the width between the docks, holds the list
    /// column at its narrowest beside a detail at its narrowest.
    pub(in crate::workspace) fn split_fits(content: f32) -> bool {
        content >= theme::PR_SPLIT_LIST_MIN_W + theme::PR_SPLIT_DETAIL_MIN_W
    }

    pub(in crate::workspace) fn of(detail_shown: bool, split_fits: bool) -> Self {
        match (detail_shown, split_fits) {
            (false, _) => Self::List,
            (true, false) => Self::Detail,
            (true, true) => Self::Split,
        }
    }

    /// Whether the list is drawn, and so can hold the keyboard.
    pub(in crate::workspace) fn shows_list(self) -> bool {
        self != Self::Detail
    }
}

/// A drag of the divider between the list and the detail, in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DividerDrag {
    anchor: f32,
    start: f32,
}

/// The list column beside a detail: the width it is given, whether it is
/// shown there, and a drag of its divider.
#[derive(Debug)]
pub(in crate::workspace) struct SplitColumn {
    /// The width between the docks at the last frame; measured before
    /// staging.
    content_width: f32,
    /// The list column's width beside a detail, as last chosen; the window
    /// may narrow what is drawn without changing it.
    preferred: f32,
    column: ListColumn,
    drag: Option<DividerDrag>,
}

impl Default for SplitColumn {
    fn default() -> Self {
        Self {
            content_width: 0.0,
            preferred: theme::PR_SPLIT_LIST_W,
            column: ListColumn::Beside,
            drag: None,
        }
    }
}

impl SplitColumn {
    /// The width between the docks this frame, before the page is staged.
    pub(super) fn measure(&mut self, content: f32) {
        self.content_width = content;
    }

    /// Whether the window holds the list beside a detail.
    pub(super) fn fits(&self) -> bool {
        PageLayout::split_fits(self.content_width)
    }

    /// Whether a detail is drawn with the list beside it.
    pub(super) fn beside(&self) -> bool {
        self.fits() && self.column == ListColumn::Beside
    }

    pub(super) fn column(&self) -> ListColumn {
        self.column
    }

    /// The list column's width beside a detail this frame.
    pub(super) fn width(&self) -> f32 {
        list_width(self.content_width, self.preferred)
    }

    /// The divider was pressed at `x`: a drag starts.
    pub(super) fn press(&mut self, x: f32) {
        self.drag = Some(DividerDrag {
            anchor: x,
            start: self.width(),
        });
    }

    /// The default width again, with no drag running.
    pub(super) fn reset_width(&mut self) {
        self.drag = None;
        self.preferred = theme::PR_SPLIT_LIST_W;
    }

    /// The pointer moved to `x`: the list follows, within what the window
    /// holds now. `None` when no drag runs, else whether the width changed.
    pub(super) fn drag_to(&mut self, x: f32) -> Option<bool> {
        let drag = self.drag?;
        let width = list_width(self.content_width, drag.start + (x - drag.anchor));
        let changed = width != self.preferred;
        self.preferred = width;
        Some(changed)
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn end_drag(&mut self) {
        self.drag = None;
    }

    pub(super) fn toggle(&mut self) {
        self.column = match self.column {
            ListColumn::Beside => ListColumn::Hidden,
            ListColumn::Hidden => ListColumn::Beside,
        };
    }

    /// The width chosen, when it is not the default, for a window's saved
    /// state.
    pub(super) fn saved_width(&self) -> Option<f32> {
        (self.preferred != theme::PR_SPLIT_LIST_W).then_some(self.preferred)
    }

    /// Take a saved window's choices; an unusable width keeps the default.
    pub(super) fn restore(&mut self, width: Option<f32>, hidden: bool) {
        self.preferred = width
            .filter(|width| width.is_finite())
            .map_or(theme::PR_SPLIT_LIST_W, |width| {
                width.max(theme::PR_SPLIT_LIST_MIN_W)
            });
        self.column = if hidden {
            ListColumn::Hidden
        } else {
            ListColumn::Beside
        };
    }
}

/// The list's scroll in a layout it left, with the row selected then.
#[derive(Debug, Clone, PartialEq)]
struct ReturnPoint {
    layout: PageLayout,
    offset: gpui::Point<gpui::Pixels>,
    cursor: Option<super::list::PrKey>,
}

/// What the list remembers across layouts: rows change shape between the
/// table, the column beside a detail, and not being drawn, so one scroll
/// offset means different rows in each.
#[derive(Debug, Default)]
pub(in crate::workspace) struct LayoutMemory {
    /// What the last staged frame drew; a change re-flows the rows.
    staged: Option<PageLayout>,
    /// Where the list stood in the layout last left, to come back to.
    return_point: Option<ReturnPoint>,
    /// The list was laid out anew this frame: once it is drawn, bring the
    /// selected row back into view.
    reveal_pending: bool,
}

impl LayoutMemory {
    /// No frame of the page is staged.
    pub(super) fn unstaged(&mut self) {
        self.staged = None;
    }

    /// This frame draws `layout`, with the list at `scroll` and `cursor`
    /// selected. Coming back to the layout last left with the same row
    /// selected returns to its exact place; any other change brings the
    /// selected row into view once the new layout is painted.
    pub(super) fn follow(
        &mut self,
        layout: PageLayout,
        scroll: &gpui::ScrollHandle,
        cursor: &Option<super::list::PrKey>,
    ) {
        let last = self.staged.replace(layout);
        let Some(last) = last.filter(|last| *last != layout) else {
            return;
        };
        let previous = self.return_point.take();
        if last.shows_list() {
            self.return_point = Some(ReturnPoint {
                layout: last,
                offset: scroll.offset(),
                cursor: cursor.clone(),
            });
        }
        if !layout.shows_list() {
            return;
        }
        match previous.filter(|point| point.layout == layout && point.cursor == *cursor) {
            Some(point) => scroll.set_offset(point.offset),
            None => self.reveal_pending = true,
        }
    }

    /// Whether this frame laid the list out anew; asking clears it.
    pub(super) fn take_reveal_pending(&mut self) -> bool {
        std::mem::take(&mut self.reveal_pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_detail_sits_beside_the_list_only_where_both_fit() {
        let fits = theme::PR_SPLIT_LIST_MIN_W + theme::PR_SPLIT_DETAIL_MIN_W;
        // (label, detail shown, content width, layout)
        let cases = [
            ("no detail", false, fits, PageLayout::List),
            ("no detail, narrow", false, 0.0, PageLayout::List),
            ("room for both", true, fits, PageLayout::Split),
            ("one pixel short", true, fits - 1.0, PageLayout::Detail),
        ];
        for (label, detail, width, layout) in cases {
            assert_eq!(
                PageLayout::of(detail, PageLayout::split_fits(width)),
                layout,
                "{label}"
            );
        }
        assert!(!PageLayout::Detail.shows_list());
        assert!(PageLayout::Split.shows_list() && PageLayout::List.shows_list());
    }

    #[test]
    fn the_list_narrows_for_the_window_without_going_below_its_minimum() {
        let detail = theme::PR_SPLIT_DETAIL_MIN_W;
        let min = theme::PR_SPLIT_LIST_MIN_W;
        // (label, content, preferred, width)
        let cases = [
            ("room for the preference", 1600.0, 500.0, 500.0),
            (
                "narrowed to leave the detail its minimum",
                detail + 400.0,
                500.0,
                400.0,
            ),
            ("never below the minimum", detail + 100.0, 500.0, min),
            (
                "a preference under the minimum is raised",
                1600.0,
                100.0,
                min,
            ),
        ];
        for (label, content, preferred, width) in cases {
            assert_eq!(list_width(content, preferred), width, "{label}");
        }
    }
}
