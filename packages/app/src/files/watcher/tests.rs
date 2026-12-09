use super::*;
use notify::EventKind;
use notify::event::EventAttributes;

#[test]
fn pathless_rescan_invalidates_the_entire_tree() {
    let (raw_tx, raw_rx) = mpsc::channel();
    let (out_tx, out_rx) = mpsc::channel();
    let mut event = Event::new(EventKind::Any);
    event.attrs.set_flag(notify::event::Flag::Rescan);
    raw_tx.send(Ok(event)).unwrap();
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);
    assert!(matches!(out_rx.try_recv(), Ok(DebouncedEvent::Bulk)));
}

fn dummy_event(path: &str) -> Result<Event, String> {
    Ok(Event {
        kind: EventKind::Any,
        paths: vec![PathBuf::from(path)],
        attrs: EventAttributes::new(),
    })
}

fn remove_event(path: &str) -> Result<Event, String> {
    Ok(Event {
        kind: EventKind::Remove(notify::event::RemoveKind::Any),
        paths: vec![PathBuf::from(path)],
        attrs: EventAttributes::new(),
    })
}

#[test]
fn debounce_loop_emits_changed_for_small_burst() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    raw_tx.send(dummy_event("a")).unwrap();
    raw_tx.send(dummy_event("b")).unwrap();
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);

    match out_rx.try_recv().unwrap() {
        DebouncedEvent::Changed { paths } => {
            assert_eq!(paths.len(), 2);
            assert_eq!(paths[0], PathBuf::from("a"));
            assert_eq!(paths[1], PathBuf::from("b"));
        }
        other => panic!("expected Changed, got {other:?}"),
    }
}

#[test]
fn debounce_loop_collapses_to_bulk_above_threshold() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    for i in 0..(BULK_THRESHOLD + 5) {
        raw_tx.send(dummy_event(&format!("p{i}"))).unwrap();
    }
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);

    assert!(matches!(out_rx.try_recv().unwrap(), DebouncedEvent::Bulk));
}

#[test]
fn debounce_loop_returns_on_disconnect() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, _out_rx) = mpsc::channel::<DebouncedEvent>();
    // `_raw_tx` would *bind* the sender for the rest of the scope —
    // underscore-prefix names live until the function returns, only
    // a bare `_` is dropped immediately. Drop explicitly so
    // `debounce_loop` sees a disconnected channel and returns.
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx); // must return promptly
}

#[test]
fn debounce_loop_handles_event_with_empty_paths() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    raw_tx
        .send(Ok(Event {
            kind: EventKind::Any,
            paths: vec![],
            attrs: EventAttributes::new(),
        }))
        .unwrap();
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);
    // No paths in the only event → flush no-ops → out channel empty.
    assert!(out_rx.try_recv().is_err());
}

#[test]
fn debounce_loop_separates_remove_from_change() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    raw_tx.send(remove_event("gone")).unwrap();
    raw_tx.send(dummy_event("kept")).unwrap();
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);

    // Removed emitted first, then Changed.
    match out_rx.try_recv().unwrap() {
        DebouncedEvent::Removed { paths } => {
            assert_eq!(paths, vec![PathBuf::from("gone")]);
        }
        other => panic!("expected Removed first, got {other:?}"),
    }
    match out_rx.try_recv().unwrap() {
        DebouncedEvent::Changed { paths } => {
            assert_eq!(paths, vec![PathBuf::from("kept")]);
        }
        other => panic!("expected Changed second, got {other:?}"),
    }
}

#[test]
fn debounce_loop_collapses_mixed_burst_to_bulk() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    // Half removes, half changes — total ≥ threshold collapses
    // both buckets to a single Bulk.
    for i in 0..(BULK_THRESHOLD / 2 + 1) {
        raw_tx.send(remove_event(&format!("r{i}"))).unwrap();
        raw_tx.send(dummy_event(&format!("c{i}"))).unwrap();
    }
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);

    assert!(matches!(out_rx.try_recv().unwrap(), DebouncedEvent::Bulk));
    assert!(out_rx.try_recv().is_err(), "Bulk must be the only event");
}

#[test]
fn absorb_drops_git_internal_paths() {
    let ev = Event {
        kind: EventKind::Any,
        paths: vec![
            PathBuf::from("/repo/.git/index"),
            PathBuf::from("/repo/.git/refs/heads/main"),
            PathBuf::from("/repo/src/main.rs"),
        ],
        attrs: EventAttributes::new(),
    };
    let mut batch = Batch::default();
    batch.absorb(ev);
    assert_eq!(batch.changed, vec![PathBuf::from("/repo/src/main.rs")]);
    assert!(batch.removed.is_empty());
}

#[test]
fn debounce_loop_swallows_pure_git_burst() {
    // Bursts containing only `.git/` paths must produce no output
    // events — the previous behaviour fed `refresh_git_status` a
    // continuous trigger that pinned ~3.5 % idle CPU.
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    raw_tx.send(dummy_event("/repo/.git/index")).unwrap();
    raw_tx
        .send(dummy_event("/repo/.git/refs/heads/main"))
        .unwrap();
    raw_tx.send(remove_event("/repo/.git/HEAD.lock")).unwrap();
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);
    assert!(out_rx.try_recv().is_err(), "no event must be emitted");
}

#[test]
fn debounce_loop_preserves_mixed_burst_outside_paths() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    raw_tx.send(dummy_event("/repo/.git/index")).unwrap();
    raw_tx.send(dummy_event("/repo/Cargo.toml")).unwrap();
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);
    match out_rx.try_recv().unwrap() {
        DebouncedEvent::Changed { paths } => {
            assert_eq!(paths, vec![PathBuf::from("/repo/Cargo.toml")]);
        }
        other => panic!("expected Changed with one path, got {other:?}"),
    }
}

#[test]
fn path_inside_git_dir_handles_nested_and_dotfile_edge_cases() {
    assert!(path_inside_git_dir(Path::new("/repo/.git/HEAD")));
    assert!(path_inside_git_dir(Path::new("/repo/sub/.git/HEAD")));
    // `.gitignore` is a file at repo root, not a `.git` directory.
    assert!(!path_inside_git_dir(Path::new("/repo/.gitignore")));
    // `.gitmodules` likewise must not be filtered.
    assert!(!path_inside_git_dir(Path::new("/repo/.gitmodules")));
    // Regular source path: untouched.
    assert!(!path_inside_git_dir(Path::new("/repo/src/main.rs")));
}

#[test]
fn debounce_loop_forwards_watcher_error() {
    let (raw_tx, raw_rx) = mpsc::channel::<Result<Event, String>>();
    let (out_tx, out_rx) = mpsc::channel::<DebouncedEvent>();
    raw_tx
        .send(Err("kernel queue overflow".to_string()))
        .unwrap();
    drop(raw_tx);
    debounce_loop(raw_rx, out_tx);

    match out_rx.try_recv().unwrap() {
        DebouncedEvent::Error(msg) => assert_eq!(msg, "kernel queue overflow"),
        other => panic!("expected Error, got {other:?}"),
    }
}
