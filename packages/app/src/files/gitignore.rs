//! Per-lane gitignore matcher for the left-dock Files view.
//!
//! Supports nested `.gitignore` files: each subdirectory with one gets a
//! `Gitignore` anchored to it, applied only to paths under that directory.
//! Discovery skips subtrees already ignored by the root rules
//! (`.gitignore` and `.git/info/exclude`) or an ancestor nested matcher.
//! `is_ignored` evaluates most-specific (deepest) to least-specific (root),
//! so a subdirectory `!negation` can override a parent rule — matching Git.

use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// Maximum directory depth `collect_nested` will descend into.
/// Prevents stack overflow on pathological trees (deep symlink cycles,
/// unusually nested vendor directories, etc.).
const MAX_COLLECT_DEPTH: usize = 50;

/// Compiled gitignore rules for one lane.
///
/// Cheap to evaluate per row; rebuilt only when any `.gitignore` file in
/// the tree changes.
pub struct GitignoreSet {
    /// Rules from the lane root (`.gitignore` + `.git/info/exclude`).
    root: Gitignore,
    /// Per-subdirectory matchers: `(dir, matcher)`.
    /// Each matcher is anchored to its own `dir` and is only applied when
    /// the query path starts with `dir`. Stored outer → inner (DFS order).
    nested: Vec<(PathBuf, Gitignore)>,
}

impl GitignoreSet {
    /// Build the matcher for `root`. Discovers nested `.gitignore` files
    /// while skipping subtrees already ignored at the root level or by any
    /// intermediate nested matcher.
    pub fn build(root: &Path) -> Self {
        let mut rb = GitignoreBuilder::new(root);
        let _ = rb.add(root.join(".gitignore"));
        let _ = rb.add(root.join(".git").join("info").join("exclude"));
        let root_gi = rb
            .build()
            .unwrap_or_else(|_| GitignoreBuilder::new(root).build().expect("empty"));

        let mut nested = Vec::new();
        collect_nested(root, &root_gi, &mut nested, 0);

        Self {
            root: root_gi,
            nested,
        }
    }

    /// `true` when `abs_path` is matched by an ignore rule and not
    /// whitelisted by a negation (`!pattern`).
    ///
    /// Evaluates from the most-specific (deepest subdirectory) matcher to
    /// the least-specific (root). The first matcher that returns `Ignore`
    /// or `Whitelist` wins, so a subdirectory negation overrides a parent
    /// ignore rule — matching real Git semantics.
    pub fn is_ignored(&self, abs_path: &Path, is_dir: bool) -> bool {
        // Build the list of applicable matchers ordered outer → inner
        // (root first, then nested by DFS insertion order = outer first).
        let applicable: Vec<&Gitignore> = std::iter::once(&self.root)
            .chain(
                self.nested
                    .iter()
                    .filter(|(dir, _)| abs_path.starts_with(dir))
                    .map(|(_, gi)| gi),
            )
            .collect();

        // Evaluate most-specific first so that a `!negation` in a
        // subdirectory can un-ignore a path an ancestor rule would ignore.
        for gi in applicable.iter().rev() {
            match gi.matched_path_or_any_parents(abs_path, is_dir) {
                ignore::Match::Ignore(_) => return true,
                ignore::Match::Whitelist(_) => return false,
                ignore::Match::None => {}
            }
        }
        false
    }
}

/// Recursively visit `dir`, appending a `Gitignore` to `out` for every
/// subdirectory that has a `.gitignore`. Subtrees already ignored by
/// `root_gi` or an ancestor nested matcher are skipped.
///
/// **Ordering invariant**: a directory's own `.gitignore` is pushed before
/// recursing into it, so the ancestor-pruning check for any child always
/// finds the parent's matcher (the `starts_with` guard makes sibling order
/// irrelevant). `depth` guards against stack overflow on pathological trees.
fn collect_nested(
    dir: &Path,
    root_gi: &Gitignore,
    out: &mut Vec<(PathBuf, Gitignore)>,
    depth: usize,
) {
    if depth >= MAX_COLLECT_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        // Skip subtrees the root-level gitignore already ignores.
        if matches!(
            root_gi.matched_path_or_any_parents(&path, true),
            ignore::Match::Ignore(_)
        ) {
            continue;
        }
        // Skip subtrees ignored by any ancestor nested matcher already
        // collected. This prevents loading a `.gitignore` that lives inside
        // a subtree that an outer rule has already marked as ignored.
        let pruned_by_nested = out
            .iter()
            .filter(|(ancestor_dir, _)| path.starts_with(ancestor_dir))
            .any(|(_, gi)| {
                matches!(
                    gi.matched_path_or_any_parents(&path, true),
                    ignore::Match::Ignore(_)
                )
            });
        if pruned_by_nested {
            continue;
        }
        let gi_path = path.join(".gitignore");
        if gi_path.is_file() {
            let mut b = GitignoreBuilder::new(&path);
            let _ = b.add(&gi_path);
            if let Ok(gi) = b.build() {
                out.push((path.clone(), gi));
            }
        }
        collect_nested(&path, root_gi, out, depth + 1);
    }
}

#[cfg(test)]
mod tests;
