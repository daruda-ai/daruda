//! Resizing the list column beside a detail and hiding or showing it.

use gpui::{Context, Window};

use super::page_layout::ListColumn;
use daruda_github::{PrAudience, PrSearchState};
use daruda_store::project::{PullRequestsAudience, PullRequestsLayout, PullRequestsState};

use crate::workspace::Workspace;

impl Workspace {
    /// The divider was pressed at `x`; a double press restores the default.
    pub(in crate::workspace) fn press_pr_divider(
        &mut self,
        x: f32,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        if click_count == 2 {
            self.mutate_durable(cx, |ws, _| ws.pages.pull_requests.column.reset_width());
        } else {
            self.pages.pull_requests.column.press(x);
        }
        cx.notify();
    }

    /// The pointer moved to `x` during a divider drag: the list follows,
    /// within what the window holds now. Whether a drag was running.
    pub(in crate::workspace) fn drag_pr_divider(&mut self, x: f32, cx: &mut Context<Self>) -> bool {
        let Some(changed) = self.pages.pull_requests.column.drag_to(x) else {
            return false;
        };
        if changed {
            cx.notify();
        }
        true
    }

    /// The release keeps the width the drag reached, for later windows too.
    pub(in crate::workspace) fn end_pr_divider_drag(&mut self, cx: &mut Context<Self>) {
        if self.pages.pull_requests.column.dragging() {
            self.mutate_durable(cx, |ws, _| ws.pages.pull_requests.column.end_drag());
            cx.notify();
        }
    }

    /// Show the open detail alone, or the list beside it again. The
    /// keyboard follows what is drawn.
    pub(in crate::workspace) fn toggle_pr_list_column(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mutate_durable(cx, |ws, _| ws.pages.pull_requests.column.toggle());
        self.focus_shown_page(window, cx);
        cx.notify();
    }

    /// Whether the page offers to hide or show the list beside its detail:
    /// only where the window holds both. `Some(true)` while it is beside.
    pub(in crate::workspace) fn pr_list_column_toggle(&self) -> Option<bool> {
        let page = &self.pages.pull_requests;
        (page.detail().is_some() && page.split_fits())
            .then_some(page.column.column() == ListColumn::Beside)
    }

    pub(in crate::workspace) fn pr_divider_dragging(&self) -> bool {
        self.pages.pull_requests.column.dragging()
    }
}

impl super::PullRequestsPage {
    /// The layout and list choices a window's saved state keeps.
    pub(in crate::workspace) fn layout_record(&self) -> PullRequestsLayout {
        PullRequestsLayout {
            audience: (self.filter != PrAudience::Mine).then_some(match self.filter {
                PrAudience::Mine => PullRequestsAudience::Mine,
                PrAudience::ReviewRequested => PullRequestsAudience::ReviewRequested,
                PrAudience::All => PullRequestsAudience::All,
            }),
            state: (self.state != PrSearchState::Open).then_some(match self.state {
                PrSearchState::Open => PullRequestsState::Open,
                PrSearchState::Merged => PullRequestsState::Merged,
                PrSearchState::Closed => PullRequestsState::Closed,
                PrSearchState::All => PullRequestsState::All,
            }),
            search_github: self.search.mode() == super::remote_search::SearchMode::GitHub,
            list_width: self.column.saved_width(),
            list_hidden: self.column.column() == ListColumn::Hidden,
        }
    }

    /// Take a saved window's choices; an unusable width keeps the default.
    /// The search field starts empty, so a GitHub search starts bare.
    pub(in crate::workspace) fn restore_layout(&mut self, record: &PullRequestsLayout) {
        self.filter = match record.audience {
            None | Some(PullRequestsAudience::Mine) => PrAudience::Mine,
            Some(PullRequestsAudience::ReviewRequested) => PrAudience::ReviewRequested,
            Some(PullRequestsAudience::All) => PrAudience::All,
        };
        self.state = match record.state {
            None | Some(PullRequestsState::Open) => PrSearchState::Open,
            Some(PullRequestsState::Merged) => PrSearchState::Merged,
            Some(PullRequestsState::Closed) => PrSearchState::Closed,
            Some(PullRequestsState::All) => PrSearchState::All,
        };
        self.search.set_mode(if record.search_github {
            super::remote_search::SearchMode::GitHub
        } else {
            super::remote_search::SearchMode::Loaded
        });
        self.column.restore(record.list_width, record.list_hidden);
    }
}

#[cfg(test)]
mod tests;
