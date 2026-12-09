use super::*;

/// System-home fixture: only some of the linked entries exist, matching
/// a real machine where most are absent.
fn fake_system_home(dir: &Path) {
    std::fs::create_dir_all(dir.join("skills")).expect("skills");
    std::fs::write(dir.join("skills").join("a.md"), b"skill").expect("skill file");
    std::fs::create_dir_all(dir.join("plugins")).expect("plugins");
    std::fs::write(dir.join("AGENTS.md"), b"agents").expect("AGENTS.md");
    std::fs::write(dir.join(CONFIG_FILE), b"model = \"gpt\"\n").expect("config.toml");
}

#[test]
fn links_present_entries_and_skips_absent_ones() {
    let source = tempfile::tempdir().expect("source");
    let dest = tempfile::tempdir().expect("dest");
    fake_system_home(source.path());

    prepare_dir_from(source.path(), dest.path()).expect("prepare");

    for present in ["skills", "plugins", "AGENTS.md"] {
        let link = dest.path().join(present);
        let meta = std::fs::symlink_metadata(&link).expect("linked entry exists");
        assert!(meta.file_type().is_symlink(), "{present} must be a symlink");
        assert_eq!(
            std::fs::read_link(&link).expect("read_link"),
            source.path().join(present)
        );
    }
    for absent in ["hooks", "plugin-state", "profile-v2", "themes", "prompts"] {
        assert!(
            std::fs::symlink_metadata(dest.path().join(absent)).is_err(),
            "{absent} is absent in the source and must be skipped"
        );
    }
}

#[test]
fn copies_config_toml_verbatim_instead_of_linking() {
    let source = tempfile::tempdir().expect("source");
    let dest = tempfile::tempdir().expect("dest");
    fake_system_home(source.path());

    prepare_dir_from(source.path(), dest.path()).expect("prepare");

    let copied = dest.path().join(CONFIG_FILE);
    let meta = std::fs::symlink_metadata(&copied).expect("config.toml exists");
    assert!(!meta.file_type().is_symlink(), "config.toml must be a copy");
    assert_eq!(
        std::fs::read(&copied).expect("read copy"),
        std::fs::read(source.path().join(CONFIG_FILE)).expect("read source")
    );
}

#[test]
fn leaves_the_source_home_unmodified() {
    let source = tempfile::tempdir().expect("source");
    let dest = tempfile::tempdir().expect("dest");
    fake_system_home(source.path());
    let before = snapshot(source.path());

    prepare_dir_from(source.path(), dest.path()).expect("prepare");

    assert_eq!(before, snapshot(source.path()));
}

#[test]
fn is_idempotent_across_repeated_runs() {
    let source = tempfile::tempdir().expect("source");
    let dest = tempfile::tempdir().expect("dest");
    fake_system_home(source.path());

    prepare_dir_from(source.path(), dest.path()).expect("first prepare");
    let after_first = snapshot(dest.path());
    prepare_dir_from(source.path(), dest.path()).expect("second prepare");

    assert_eq!(after_first, snapshot(dest.path()));
    assert!(
        std::fs::symlink_metadata(dest.path().join("skills"))
            .expect("skills link")
            .file_type()
            .is_symlink()
    );
}

#[test]
fn creates_a_missing_destination_dir() {
    let source = tempfile::tempdir().expect("source");
    let parent = tempfile::tempdir().expect("parent");
    fake_system_home(source.path());
    let dest = parent.path().join("account-uuid");

    prepare_dir_from(source.path(), &dest).expect("prepare");

    assert!(dest.is_dir());
}

#[test]
fn keeps_an_account_owned_config_toml() {
    let source = tempfile::tempdir().expect("source");
    let dest = tempfile::tempdir().expect("dest");
    fake_system_home(source.path());
    std::fs::write(dest.path().join(CONFIG_FILE), b"model = \"edited\"\n").expect("write");

    prepare_dir_from(source.path(), dest.path()).expect("prepare");

    assert_eq!(
        std::fs::read(dest.path().join(CONFIG_FILE)).expect("read"),
        b"model = \"edited\"\n"
    );
}

/// Sorted `(relative path, kind + contents)` of a whole tree, without
/// following symlinks — used to prove the source home is untouched.
fn snapshot(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    collect(dir, dir, &mut out);
    out.sort();
    out
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("read_dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .expect("relative")
            .to_string_lossy()
            .into_owned();
        let kind = std::fs::symlink_metadata(&path)
            .expect("metadata")
            .file_type();
        if kind.is_symlink() {
            let target = std::fs::read_link(&path).expect("read_link");
            out.push((rel, format!("link:{}", target.display())));
        } else if kind.is_dir() {
            out.push((rel, "dir".to_string()));
            collect(root, &path, out);
        } else {
            let body = std::fs::read(&path).expect("read file");
            out.push((rel, format!("file:{}", String::from_utf8_lossy(&body))));
        }
    }
}
