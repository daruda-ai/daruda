//! Tree-flatten walker — produces the linear `VisibleEntry` list that
//! the left dock `uniform_list` consumes.
//!
//! Also owns `VisibleEntry` (flattened dock row) and
//! `build_status_index` (git-status collapse). Free functions over
//! `&FileTree`; no `Workspace` access.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::files::gitignore::GitignoreSet;
use crate::files::tree::{Entry, EntryId, EntryKind, FileTree};
use crate::lane::git::GitWorktreeStatus;
use crate::lane::paths::LanePaths;

// ----------------------------------------------------------------
// VisibleEntry — flattened row for `uniform_list`
// ----------------------------------------------------------------

/// One row of the linear visible list. All fields are owned so the
/// `Arc<Vec<VisibleEntry>>` can move into a `'static` `uniform_list`
/// closure.
#[derive(Clone, Debug)]
pub(in crate::workspace) struct VisibleEntry {
    pub entry_id: EntryId,
    pub path: PathBuf,
    pub name: String,
    pub kind: EntryKind,
    pub is_symlink: bool,
    pub is_ignored: bool,
    /// Depth in the tree. Root's children are depth 0; their children
    /// depth 1; etc.
    pub depth: usize,
    pub is_expanded: bool,
    /// Keyboard cursor is on this row — drives the selected background.
    /// Mouse click also moves the cursor here, so the visible
    /// "selected" row always tracks the user's last interaction
    /// regardless of which file viewer pane currently has focus.
    pub is_keyboard_focused: bool,
    /// Status character from `git status --porcelain`. `None` when the
    /// path is absent from the cache. Used by the row badge.
    pub git_status: Option<char>,
}

// ----------------------------------------------------------------
// status_index — flatten GitWorktreeStatus into a path → char HashMap
// ----------------------------------------------------------------

/// Build a `path → status char` index keyed as git reports paths: relative
/// to the working-tree root, not to the lane. `None` returns an empty map.
///
/// Staged status wins over unstaged when a path appears in both.
pub(in crate::workspace) fn repo_status_index(
    status: Option<&GitWorktreeStatus>,
) -> HashMap<PathBuf, char> {
    let mut idx: HashMap<PathBuf, char> = HashMap::new();
    let Some(s) = status else { return idx };
    for e in &s.staged {
        idx.insert(e.path.clone(), e.x);
    }
    for e in &s.unstaged {
        idx.entry(e.path.clone()).or_insert(e.y);
    }
    idx
}

/// [`repo_status_index`] re-keyed lane-relative, the way the file tree names
/// its entries. The two differ for a lane opened at a subdirectory of its
/// repository; a change outside that subdirectory is not the lane's to show.
pub(in crate::workspace) fn build_status_index(
    status: Option<&GitWorktreeStatus>,
    paths: &LanePaths<'_>,
) -> HashMap<PathBuf, char> {
    repo_status_index(status)
        .into_iter()
        .filter_map(|(path, status)| {
            let lane_relative = paths.to_wt_relative(&paths.from_git_status(&path))?;
            Some((lane_relative, status))
        })
        .collect()
}

/// What a flatten reads: the same for every directory it descends into.
pub(super) struct TreeWalk<'a> {
    pub tree: &'a FileTree,
    pub status_index: &'a HashMap<PathBuf, char>,
    pub keyboard_focus: Option<EntryId>,
    pub gitignore: Option<&'a GitignoreSet>,
    pub show_hidden: bool,
}

impl TreeWalk<'_> {
    /// Every visible row under the tree's root, in display order.
    pub(super) fn flatten(&self) -> Vec<VisibleEntry> {
        let mut out = Vec::new();
        self.walk_into(self.tree.root_id, 0, &mut out);
        out
    }

    fn walk_into(&self, parent_id: EntryId, parent_depth: usize, out: &mut Vec<VisibleEntry>) {
        let tree = self.tree;
        let emit_self = parent_id != tree.root_id;
        if emit_self && let Some(entry) = tree.entry(parent_id) {
            out.push(self.visible_from(entry, parent_depth));
        }
        let child_depth = if emit_self {
            parent_depth + 1
        } else {
            parent_depth
        };
        let parent_expanded = parent_id == tree.root_id || tree.is_expanded(parent_id);
        if !parent_expanded {
            return;
        }
        for child in tree.child_entries(parent_id) {
            if !self.show_hidden && child.is_hidden {
                continue;
            }
            if child.kind.is_dir() {
                self.walk_into(child.id, child_depth, out);
            } else {
                out.push(self.visible_from(child, child_depth));
            }
        }
    }

    fn visible_from(&self, entry: &Entry, depth: usize) -> VisibleEntry {
        let tree = self.tree;
        let is_ignored = self
            .gitignore
            .map(|g| g.is_ignored(&tree.root.join(&entry.path), entry.kind.is_dir()))
            .unwrap_or(false);
        VisibleEntry {
            entry_id: entry.id,
            path: entry.path.clone(),
            name: entry.name.clone(),
            kind: entry.kind,
            is_symlink: entry.is_symlink,
            is_ignored,
            depth,
            is_expanded: entry.kind.is_dir() && tree.is_expanded(entry.id),
            is_keyboard_focused: self.keyboard_focus == Some(entry.id),
            git_status: self.status_index.get(&entry.path).copied(),
        }
    }
}
