//! Find-panel state for the file viewer (GPUI-free).
//!
//! `FileViewerSearch` holds the live query + match state, and the `PaneFileView`
//! `search_*` methods that drive it live here. This is the `PaneFileView`-side
//! counterpart to the workspace-side `search_ops.rs` (`impl Workspace`).

use super::{FileViewMode, PaneFileContent, PaneFileView, VisualRow};

/// Live state of the find panel inside the file viewer.
pub(in crate::workspace) struct FileViewerSearch {
    /// The current query string typed by the user.
    pub query: String,
    /// Row indices (into `active_rows()`) that contain the query string.
    pub matches: Vec<usize>,
    /// Index into `matches` that is currently highlighted.
    /// `None` when the query is empty or there are no matches.
    pub focused: Option<usize>,
}

impl PaneFileView {
    /// Open the search panel. Resets the query to empty if the panel was already open.
    pub(in crate::workspace) fn search_open(&mut self) {
        if self.search.is_none() {
            self.search = Some(FileViewerSearch {
                query: String::new(),
                matches: Vec::new(),
                focused: None,
            });
        }
    }

    /// Close the search panel.
    pub(in crate::workspace) fn search_close(&mut self) {
        self.search = None;
    }

    /// Update the search query from the TextInput widget and recompute matches.
    pub(in crate::workspace) fn search_update_query(&mut self, query: &str) {
        if let Some(s) = &mut self.search {
            s.query = query.to_string();
        }
        self.search_recompute();
    }

    /// Advance the focused match to the next one (wraps around).
    pub(in crate::workspace) fn search_next_match(&mut self) {
        if let Some(s) = &mut self.search {
            if s.matches.is_empty() {
                return;
            }
            s.focused = Some(match s.focused {
                None => 0,
                Some(i) => (i + 1) % s.matches.len(),
            });
        }
    }

    /// Move the focused match to the previous one (wraps around).
    pub(super) fn search_prev_match(&mut self) {
        if let Some(s) = &mut self.search {
            if s.matches.is_empty() {
                return;
            }
            s.focused = Some(match s.focused {
                None => s.matches.len().saturating_sub(1),
                Some(0) => s.matches.len() - 1,
                Some(i) => i - 1,
            });
        }
    }

    /// Row index of the currently focused match, or `None`.
    pub(in crate::workspace) fn search_focused_row(&self) -> Option<usize> {
        let s = self.search.as_ref()?;
        let fi = s.focused?;
        s.matches.get(fi).copied()
    }

    /// Recompute which rows match the current query.
    fn search_recompute(&mut self) {
        let Some(mut s) = self.search.take() else {
            return;
        };
        s.matches.clear();
        s.focused = None;
        if !s.query.is_empty() {
            let query_lower = s.query.to_lowercase();

            // Preview mode: search block plain text (one match index = one block index).
            if let PaneFileContent::LoadedMarkdown { blocks, .. } = &self.content
                && self.view_mode == FileViewMode::Preview
            {
                for (i, block) in blocks.iter().enumerate() {
                    let text = super::markdown_viewer::md_block_plain_text(block);
                    if text.to_lowercase().contains(&query_lower) {
                        s.matches.push(i);
                    }
                }
            } else {
                let rows: &[VisualRow] = match &self.content {
                    PaneFileContent::LoadedRaw { .. } => &[],
                    PaneFileContent::LoadedDiff {
                        rows_all,
                        rows_no_ctx,
                        ..
                    } => {
                        if self.hide_unchanged {
                            rows_no_ctx
                        } else {
                            rows_all
                        }
                    }
                    PaneFileContent::LoadedMarkdown { raw_rows, .. } => raw_rows,
                    _ => &[],
                };
                for (i, row) in rows.iter().enumerate() {
                    if row.content.to_lowercase().contains(&query_lower) {
                        s.matches.push(i);
                    }
                }
            }

            if !s.matches.is_empty() {
                s.focused = Some(0);
            }
        }
        self.search = Some(s);
    }
}

#[cfg(test)]
mod tests;
