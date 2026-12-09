use super::*;
use crate::lane::git::{GitFileEntry, GitWorktreeStatus};
use std::collections::HashSet;
use std::path::Path;

fn entry(x: char, y: char, path: &str) -> GitFileEntry {
    GitFileEntry {
        x,
        y,
        path: PathBuf::from(path),
        ..Default::default()
    }
}

/// `LanePaths` borrows from the caller's `Path` storage. The
/// helper uses `from_git_status(p)` (repo-root-relative → absolute)
/// and `strip_prefix_or_self(wt_path).parent()` to derive the
/// dir-group key. For tests we set `wt_path == repo_root` so the
/// repo-root-relative input round-trips back to the same string the
/// render pipeline groups by.
/// Path-only projection of [`visible_file_rows`] — the row indices are
/// pinned separately, and ordering reads clearer without them.
fn ordered_visible_paths(
    status: &GitWorktreeStatus,
    collapsed: &HashSet<String>,
    wt_paths: &LanePaths<'_>,
) -> Vec<PathBuf> {
    visible_file_rows(status, collapsed, wt_paths)
        .into_iter()
        .map(|(_, path)| path)
        .collect()
}

fn paths_for(root: &Path) -> LanePaths<'_> {
    LanePaths {
        wt_path: root,
        repo_root: Some(root),
    }
}

#[test]
fn ordered_visible_paths_alphabetical_across_groups() {
    let root = Path::new("/repo");
    let status = GitWorktreeStatus {
        staged: vec![entry('M', ' ', "src/lib.rs")],
        unstaged: vec![
            entry(' ', 'M', "Cargo.toml"),
            entry(' ', 'M', "src/foo/a.rs"),
        ],
        ..Default::default()
    };
    let collapsed: HashSet<String> = HashSet::new();
    let paths = ordered_visible_paths(&status, &collapsed, &paths_for(root));
    assert_eq!(
        paths,
        vec![
            PathBuf::from("src/lib.rs"),
            PathBuf::from("src/foo/a.rs"),
            PathBuf::from("Cargo.toml"),
        ],
        "directory groups first (alphabetical by dir path), then root \
             entries last; alphabetical within each group"
    );
}

#[test]
fn ordered_visible_paths_skips_collapsed_dirs() {
    let root = Path::new("/repo");
    let status = GitWorktreeStatus {
        staged: vec![],
        unstaged: vec![
            entry(' ', 'M', "Cargo.toml"),
            entry(' ', 'M', "src/foo/a.rs"),
            entry(' ', 'M', "src/foo/b.rs"),
            entry(' ', 'M', "src/lib.rs"),
        ],
        ..Default::default()
    };
    let mut collapsed: HashSet<String> = HashSet::new();
    collapsed.insert("src/foo".to_string());
    let paths = ordered_visible_paths(&status, &collapsed, &paths_for(root));
    assert_eq!(
        paths,
        vec![PathBuf::from("src/lib.rs"), PathBuf::from("Cargo.toml"),],
        "src/foo entries hidden; src/lib.rs remains as dir group, \
             Cargo.toml stays last as a root entry"
    );
}

#[test]
fn ordered_visible_paths_unifies_staged_and_unstaged() {
    // A file with both staged + unstaged changes (`MM`) appears
    // once in the visible list.
    let root = Path::new("/repo");
    let status = GitWorktreeStatus {
        staged: vec![entry('M', 'M', "file.rs")],
        unstaged: vec![entry('M', 'M', "file.rs")],
        ..Default::default()
    };
    let collapsed: HashSet<String> = HashSet::new();
    let paths = ordered_visible_paths(&status, &collapsed, &paths_for(root));
    assert_eq!(paths, vec![PathBuf::from("file.rs")]);
}

/// A directory header owns a row of its own, so the cursor's position in
/// the file-only list is not the row the list draws it at. Scrolling to
/// the former lands short by one row per group above the cursor.
#[test]
fn visible_file_rows_carry_the_row_index_the_list_draws_at() {
    let root = Path::new("/repo");
    let status = GitWorktreeStatus {
        staged: vec![],
        unstaged: vec![entry(' ', 'M', "src/a.rs"), entry(' ', 'M', "Cargo.toml")],
        ..Default::default()
    };
    let collapsed: HashSet<String> = HashSet::new();
    assert_eq!(
        visible_file_rows(&status, &collapsed, &paths_for(root)),
        vec![
            (1, PathBuf::from("src/a.rs")),
            (2, PathBuf::from("Cargo.toml")),
        ],
        "row 0 is the `src` directory header"
    );
}

fn against(files: &[&str]) -> Result<AgainstBase, BaseProblem> {
    use crate::lane::git::base::{BaseTips, ResolvedBase};
    Ok(AgainstBase {
        tips: BaseTips {
            base: ResolvedBase {
                label: "origin/main".into(),
                sha: "b".into(),
            },
            head: "h".into(),
        },
        merge_base: "m".into(),
        files: files
            .iter()
            .map(|p| RangeFile {
                path: PathBuf::from(p),
                old_path: None,
                status: 'M',
                added: 1,
                removed: 0,
            })
            .collect(),
        commits: 2,
    })
}

#[test]
fn base_rows_list_the_section_under_one_header() {
    let found = against(&["a.rs", "z.rs"]);
    let rows = base_rows(Some(&found), false);
    assert!(matches!(
        &rows[0],
        GitChangesRow::BaseHeader(BaseHeaderRow::Summary { base, files: 2, commits: 2, collapsed: false })
            if base == "origin/main"
    ));
    let paths: Vec<_> = rows[1..]
        .iter()
        .map(|row| match row {
            GitChangesRow::BaseFile(f) => f.path.clone(),
            _ => panic!("only files follow the header"),
        })
        .collect();
    assert_eq!(paths, vec![PathBuf::from("a.rs"), PathBuf::from("z.rs")]);
    assert_eq!(
        base_rows(Some(&found), true).len(),
        1,
        "a folded section keeps its header"
    );
}

#[test]
fn base_rows_are_absent_with_nothing_to_compare_and_explain_an_unreadable_base() {
    assert!(base_rows(None, false).is_empty());
    assert!(base_rows(Some(&against(&[])), false).is_empty());
    for quiet in [
        BaseProblem::NoBaseConfigured,
        BaseProblem::OnBaseBranch,
        BaseProblem::UnbornHead,
        BaseProblem::Git("boom".into()),
    ] {
        assert!(base_rows(Some(&Err(quiet)), false).is_empty());
    }
    assert!(matches!(
        base_rows(Some(&Err(BaseProblem::NotFound("dev".into()))), false).as_slice(),
        [GitChangesRow::BaseHeader(BaseHeaderRow::BaseMissing(name))] if name == "dev"
    ));
    assert!(matches!(
        base_rows(Some(&Err(BaseProblem::NoMergeBase)), false).as_slice(),
        [GitChangesRow::BaseHeader(BaseHeaderRow::NoMergeBase)]
    ));
}

#[test]
fn ordered_visible_paths_empty_when_no_changes() {
    let root = Path::new("/repo");
    let status = GitWorktreeStatus::default();
    let collapsed: HashSet<String> = HashSet::new();
    let paths = ordered_visible_paths(&status, &collapsed, &paths_for(root));
    assert!(paths.is_empty());
}
