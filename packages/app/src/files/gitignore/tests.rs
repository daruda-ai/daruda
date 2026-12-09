use super::*;
use std::fs;

#[test]
fn root_gitignore_matches_target_dir() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    let set = GitignoreSet::build(root);
    assert!(set.is_ignored(&root.join("target"), true));
    assert!(set.is_ignored(&root.join("target/debug/foo"), false));
    assert!(!set.is_ignored(&root.join("src/lib.rs"), false));
}

#[test]
fn root_gitignore_respects_negation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(".gitignore"), "*.log\n!keep.log\n").unwrap();
    let set = GitignoreSet::build(root);
    assert!(set.is_ignored(&root.join("debug.log"), false));
    assert!(!set.is_ignored(&root.join("keep.log"), false));
}

#[test]
fn missing_gitignore_returns_unignored() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let set = GitignoreSet::build(root);
    assert!(!set.is_ignored(&root.join("anything"), false));
    assert!(!set.is_ignored(&root.join("any/dir"), true));
}

#[test]
fn nested_gitignore_applies_inside_subdir() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    fs::create_dir_all(root.join("packages/ui")).unwrap();
    fs::write(root.join("packages/ui/.gitignore"), "*.generated.ts\n").unwrap();

    let set = GitignoreSet::build(root);

    // Root rule fires everywhere.
    assert!(set.is_ignored(&root.join("debug.log"), false));
    // Nested rule fires only inside its directory.
    assert!(set.is_ignored(&root.join("packages/ui/api.generated.ts"), false));
    // Nested rule does NOT fire at the root level.
    assert!(!set.is_ignored(&root.join("api.generated.ts"), false));
    // Nested rule does NOT fire in a sibling directory.
    assert!(!set.is_ignored(&root.join("packages/core/api.generated.ts"), false));
}

#[test]
fn does_not_load_gitignore_inside_ignored_dir() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    fs::create_dir_all(root.join("target/debug")).unwrap();
    // Negation inside the already-ignored directory must be ignored.
    fs::write(root.join("target/.gitignore"), "!important\n").unwrap();
    fs::write(root.join("target/debug/binary"), "").unwrap();

    let set = GitignoreSet::build(root);
    assert!(set.is_ignored(&root.join("target"), true));
    assert!(set.is_ignored(&root.join("target/debug/binary"), false));
}

#[test]
fn nested_negation_overrides_root_rule() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    // Root ignores all .log files.
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    fs::create_dir_all(root.join("packages/ui")).unwrap();
    // packages/ui un-ignores debug.log specifically.
    fs::write(root.join("packages/ui/.gitignore"), "!debug.log\n").unwrap();

    let set = GitignoreSet::build(root);

    // Root rule still fires outside packages/ui.
    assert!(set.is_ignored(&root.join("app.log"), false));
    assert!(set.is_ignored(&root.join("packages/debug.log"), false));
    // Nested negation overrides root rule inside packages/ui.
    assert!(!set.is_ignored(&root.join("packages/ui/debug.log"), false));
    // Other .log files inside packages/ui are still ignored.
    assert!(set.is_ignored(&root.join("packages/ui/error.log"), false));
}

#[test]
fn nested_gitignore_inside_nested_ignored_subtree_is_not_loaded() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    // packages/.gitignore ignores the dist/ subdirectory.
    fs::create_dir_all(root.join("packages/dist")).unwrap();
    fs::write(root.join("packages/.gitignore"), "dist/\n").unwrap();
    // packages/dist/.gitignore tries to un-ignore something — must not be loaded.
    fs::write(root.join("packages/dist/.gitignore"), "!app.js\n").unwrap();

    let set = GitignoreSet::build(root);

    // dist/ itself is ignored.
    assert!(set.is_ignored(&root.join("packages/dist"), true));
    // app.js inside dist/ remains ignored despite the inner negation
    // (the inner .gitignore must not have been loaded).
    assert!(set.is_ignored(&root.join("packages/dist/app.js"), false));
}
