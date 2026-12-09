use super::*;

#[test]
fn pathless_rescan_refreshes_refs_and_worktree() {
    let mut event = Event::new(notify::EventKind::Any);
    event.attrs.set_flag(notify::event::Flag::Rescan);
    assert_eq!(
        signal_for(Path::new("/repo/.git"), &event),
        GitDirSignal::BOTH
    );
}

fn classify(rel: &str) -> Option<GitDirSignal> {
    classify_git_path(Path::new(rel))
}

/// The table this watcher exists for. Getting a row wrong costs either a
/// stale panel (dropping something that mattered) or the idle-CPU burn
/// that made the old code drop `.git` wholesale (keeping churn).
#[test]
fn git_paths_classify_by_what_they_invalidate() {
    // Ref movement — fetch, push, branch create/delete.
    assert_eq!(
        classify("refs/remotes/origin/main"),
        Some(GitDirSignal::REFS)
    );
    assert_eq!(classify("refs/heads/side"), Some(GitDirSignal::REFS));
    assert_eq!(classify("packed-refs"), Some(GitDirSignal::REFS));

    // Staging and conflict state.
    assert_eq!(classify("index"), Some(GitDirSignal::WORKTREE));
    assert_eq!(classify("MERGE_HEAD"), Some(GitDirSignal::WORKTREE));
    assert_eq!(classify("rebase-merge/done"), Some(GitDirSignal::WORKTREE));

    // A checkout moves both.
    assert_eq!(classify("HEAD"), Some(GitDirSignal::BOTH));

    // Churn that changes nothing daruda shows.
    assert_eq!(classify("objects/ab/cdef0123"), None);
    assert_eq!(classify("logs/refs/heads/main"), None);
    assert_eq!(classify("lfs/objects/aa/bb"), None);
    assert_eq!(classify("fsmonitor--daemon/cookies/x"), None);
    // Seen from the common dir; the linked lane watches this itself.
    assert_eq!(classify("worktrees/side/index"), None);
    assert_eq!(classify("FETCH_HEAD"), None);
    assert_eq!(classify("COMMIT_EDITMSG"), None);
    assert_eq!(classify("index.lock"), None);
    assert_eq!(classify(""), None);

    // An unknown name refreshes rather than risks a stale panel.
    assert_eq!(classify("SOME_NEW_GIT_FILE"), Some(GitDirSignal::BOTH));
}

/// A fetch writes objects and a reflog entry beside the one ref update.
/// The window has to collapse that to a single refs-only signal, or the
/// object traffic alone would drive a refresh per file.
#[test]
fn a_fetch_shaped_burst_collapses_to_one_refs_signal() {
    let git_dir = Path::new("/repo/.git");
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<GitDirEvent>();
    for path in [
        "/repo/.git/objects/ad/a51f69",
        "/repo/.git/objects/b7/bb7093",
        "/repo/.git/FETCH_HEAD",
        "/repo/.git/refs/remotes/origin/main",
        "/repo/.git/logs/refs/remotes/origin/main",
    ] {
        raw_tx
            .send(Ok(Event {
                kind: notify::EventKind::Any,
                paths: vec![PathBuf::from(path)],
                attrs: notify::event::EventAttributes::new(),
            }))
            .unwrap();
    }
    drop(raw_tx);
    debounce_loop(git_dir, raw_rx, out_tx);

    assert!(matches!(
        out_rx.try_recv(),
        Ok(GitDirEvent::Changed(GitDirSignal::REFS))
    ));
    assert!(
        out_rx.try_recv().is_err(),
        "the burst must produce exactly one signal"
    );
}

/// A burst of pure noise must not wake the caches at all — this is the
/// property whose absence pinned idle CPU before `.git` was dropped.
#[test]
fn a_pure_noise_burst_emits_nothing() {
    let git_dir = Path::new("/repo/.git");
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<GitDirEvent>();
    for path in ["/repo/.git/objects/00/11", "/repo/.git/index.lock"] {
        raw_tx
            .send(Ok(Event {
                kind: notify::EventKind::Any,
                paths: vec![PathBuf::from(path)],
                attrs: notify::event::EventAttributes::new(),
            }))
            .unwrap();
    }
    drop(raw_tx);
    debounce_loop(git_dir, raw_rx, out_tx);
    assert!(out_rx.try_recv().is_err());
}

#[test]
fn watcher_errors_are_forwarded_after_pending_changes() {
    let git_dir = Path::new("/repo/.git");
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<GitDirEvent>();
    raw_tx
        .send(Ok(Event {
            kind: notify::EventKind::Any,
            paths: vec![PathBuf::from("/repo/.git/HEAD")],
            attrs: notify::event::EventAttributes::new(),
        }))
        .unwrap();
    raw_tx.send(Err("watch failed".into())).unwrap();
    drop(raw_tx);
    debounce_loop(git_dir, raw_rx, out_tx);

    assert!(matches!(
        out_rx.try_recv(),
        Ok(GitDirEvent::Changed(GitDirSignal::BOTH))
    ));
    assert!(matches!(
        out_rx.try_recv(),
        Ok(GitDirEvent::Error(error)) if error == "watch failed"
    ));
}
