use super::*;

fn names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Only old directories with a listed prefix go: a recent one may belong
/// to a running preparation, and nothing else here is this sweep's.
#[test]
fn only_old_prefixed_directories_are_removed() {
    let root = tempfile::tempdir().unwrap();
    for name in [
        ".install-dead",
        ".npm-dead",
        "version-1.0.0",
        ".invalid-kept",
    ] {
        fs::create_dir(root.path().join(name)).unwrap();
        fs::write(root.path().join(name).join("file"), b"x").unwrap();
    }
    // Prefixed, but not directories.
    fs::write(root.path().join(".install.lock"), b"").unwrap();
    fs::write(root.path().join(".install-file"), b"").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        root.path().join("version-1.0.0"),
        root.path().join(".npm-link"),
    )
    .unwrap();
    let prefixes = [".install-", ".npm-"];
    let all = names(root.path());
    let now = SystemTime::now();

    remove(
        root.path(),
        &prefixes,
        now + ABANDONED_AFTER - Duration::from_secs(30),
    );
    assert_eq!(names(root.path()), all, "a recent directory may be in use");
    // A clock that moved backwards makes nothing look old.
    remove(root.path(), &prefixes, now - Duration::from_secs(3600));
    assert_eq!(names(root.path()), all);

    remove(
        root.path(),
        &prefixes,
        now + ABANDONED_AFTER + Duration::from_secs(30),
    );
    let left = names(root.path());
    assert!(!left.iter().any(|name| name.ends_with("-dead")), "{left:?}");
    assert_eq!(left.len(), all.len() - 2, "{left:?}");
    assert!(root.path().join("version-1.0.0/file").exists());

    remove(&root.path().join("missing"), &prefixes, now);
}

/// The threshold itself counts as abandoned.
#[test]
fn a_directory_exactly_at_the_threshold_is_removed() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join(".install-edge");
    fs::create_dir(&directory).unwrap();
    let modified = fs::metadata(&directory).unwrap().modified().unwrap();

    remove(root.path(), &[".install-"], modified + ABANDONED_AFTER);
    assert!(!directory.exists());
}
