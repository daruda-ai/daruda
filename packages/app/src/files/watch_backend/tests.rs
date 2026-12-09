use super::*;

#[test]
fn overflow_is_bounded_and_requests_a_pathless_rescan() {
    let (tx, rx) = mpsc::sync_channel(1);
    let overflow = AtomicBool::new(false);
    assert!(deliver(&tx, Ok(Event::new(EventKind::Any)), &overflow));
    for _ in 0..1000 {
        assert!(deliver(&tx, Ok(Event::new(EventKind::Any)), &overflow));
    }
    assert!(overflow.swap(false, Ordering::AcqRel));
    assert!(rx.try_recv().is_ok());
    assert!(rx.try_recv().is_err());
    assert!(deliver(&tx, Ok(rescan()), &overflow));
    let event = rx.try_recv().unwrap().unwrap();
    assert!(event.need_rescan());
    assert!(event.paths.is_empty());
    drop(rx);
    assert!(!deliver(&tx, Ok(rescan()), &overflow));
}

fn event(kind: EventKind, path: &str) -> Event {
    Event::new(kind).add_path(PathBuf::from(path))
}

#[test]
fn resolved_paths_return_in_the_spelling_the_caller_watched() {
    let reroot = Reroot {
        resolved: PathBuf::from("/private/var/repo"),
        given: PathBuf::from("/var/repo"),
    };
    let mut moved = event(EventKind::Any, "/private/var/repo/src/a.rs");
    moved.paths.push(PathBuf::from("/private/var/repo"));
    moved.paths.push(PathBuf::from("/elsewhere/b.rs"));
    reroot.apply(&mut moved);
    assert_eq!(
        moved.paths,
        [
            PathBuf::from("/var/repo/src/a.rs"),
            PathBuf::from("/var/repo"),
            PathBuf::from("/elsewhere/b.rs"),
        ]
    );
}

#[test]
fn a_path_already_in_the_given_spelling_is_left_alone() {
    let reroot = Reroot {
        resolved: PathBuf::from("/a"),
        given: PathBuf::from("/a/b/link"),
    };
    let mut inside = event(EventKind::Any, "/a/b/link/x");
    reroot.apply(&mut inside);
    assert_eq!(inside.paths, [PathBuf::from("/a/b/link/x")]);
}

/// The tempdir test re-spells the root only on macOS; a symlink does it
/// on every Unix, so Linux CI also covers `Reroot::new`.
#[cfg(unix)]
#[test]
fn events_under_a_symlinked_root_keep_the_link_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let (tx, rx) = mpsc::sync_channel(256);
    let _backend = WatchBackend::new(link.clone(), tx).unwrap();
    let file = link.join("created.txt");
    std::fs::write(&file, "x").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "No event arrived in the link's spelling"
        );
        if rx
            .recv_timeout(Duration::from_millis(100))
            .is_ok_and(|event| event.is_ok_and(|event| event.paths.contains(&file)))
        {
            break;
        }
    }
}

#[test]
fn only_a_removal_or_rename_of_the_root_itself_moves_it() {
    use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};
    let root = Path::new("/repo");
    assert!(moves_root(
        &event(EventKind::Remove(RemoveKind::Folder), "/repo"),
        root
    ));
    assert!(moves_root(
        &event(
            EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            "/repo"
        ),
        root
    ));
    assert!(!moves_root(
        &event(EventKind::Remove(RemoveKind::File), "/repo/a.rs"),
        root
    ));
    assert!(!moves_root(
        &event(EventKind::Create(CreateKind::Folder), "/repo"),
        root
    ));
}

#[test]
fn replacing_the_watched_directory_reattaches_to_the_new_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("watched");
    std::fs::create_dir(&root).unwrap();
    let (tx, rx) = mpsc::sync_channel(256);
    let _backend = WatchBackend::new(root.clone(), tx).unwrap();
    std::fs::rename(&root, dir.path().join("old")).unwrap();
    std::fs::create_dir(&root).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "Watcher never reattached"
        );
        if rx
            .recv_timeout(Duration::from_millis(100))
            .is_ok_and(|event| event.is_ok_and(|event| event.need_rescan()))
        {
            break;
        }
    }
    let file = root.join("after.txt");
    std::fs::write(&file, "after reattach").unwrap();
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "Replacement watcher missed the new file"
        );
        if rx
            .recv_timeout(Duration::from_millis(100))
            .is_ok_and(|event| event.is_ok_and(|event| event.paths.contains(&file)))
        {
            break;
        }
    }
}
