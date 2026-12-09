use super::*;
use daruda_agent::SessionStatus;
use daruda_agent::hooks::status_file::{StatusFile, path_for, write_atomic};
use std::time::{Duration, Instant};

#[test]
fn enumerate_status_dir_returns_changed_for_json_only() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.json"), "{}").unwrap();
    std::fs::write(dir.path().join("b.json"), "{}").unwrap();
    std::fs::write(dir.path().join("note.txt"), "noise").unwrap();

    let events = enumerate_status_dir(dir.path());

    assert_eq!(
        events.len(),
        2,
        "expected 2 Changed events (json only), got {events:?}"
    );
    for ev in &events {
        match ev {
            StatusEvent::Changed(path) => {
                assert_eq!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("json"),
                    "non-json file leaked: {path:?}"
                );
            }
            StatusEvent::Removed { .. } => {
                panic!("enumerate should never emit Removed, got {ev:?}");
            }
        }
    }
    // note.txt must not appear
    let has_txt = events.iter().any(|ev| match ev {
        StatusEvent::Changed(p) => p.file_name().and_then(|n| n.to_str()) == Some("note.txt"),
        _ => false,
    });
    assert!(!has_txt, "note.txt should be excluded");
}

#[test]
fn classify_create_produces_changed() {
    use notify::EventKind;
    use notify::event::CreateKind;
    let path = std::path::PathBuf::from("/tmp/ses-1.json");
    let mut ev = notify::Event::new(EventKind::Create(CreateKind::Any));
    ev.paths.push(path.clone());
    assert!(matches!(&classify_status_event(&ev)[..], [StatusEvent::Changed(p)] if *p == path));
}

#[test]
fn classify_remove_produces_removed_with_stem() {
    use notify::EventKind;
    use notify::event::RemoveKind;
    let mut ev = notify::Event::new(EventKind::Remove(RemoveKind::Any));
    ev.paths.push(std::path::PathBuf::from("/tmp/ses-42.json"));
    assert!(
        matches!(&classify_status_event(&ev)[..], [StatusEvent::Removed { key }] if key == "ses-42")
    );
}

#[test]
fn classify_non_json_is_skipped() {
    use notify::EventKind;
    use notify::event::CreateKind;
    let mut ev = notify::Event::new(EventKind::Create(CreateKind::Any));
    ev.paths.push(std::path::PathBuf::from("/tmp/readme.txt"));
    assert!(classify_status_event(&ev).is_empty());
}

/// Wait up to `timeout` for an event matching `pred`. Drains other
/// noise events (FSEvents on macOS sometimes emits Create then
/// Modify for one logical write).
fn wait_for<F>(
    rx: &mpsc::Receiver<StatusEvent>,
    timeout: Duration,
    mut pred: F,
) -> Option<StatusEvent>
where
    F: FnMut(&StatusEvent) -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(50))
            && pred(&ev)
        {
            return Some(ev);
        }
    }
    None
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn watcher_emits_changed_on_atomic_write() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    let dir = tempfile::TempDir::new().unwrap();
    let (rx, _watcher) = spawn_status_watcher(dir.path().to_path_buf());

    // Give the watcher a moment to attach.
    std::thread::sleep(Duration::from_millis(150));

    let file = StatusFile::new_hook("ses-1", "/tmp/x", SessionStatus::Working, "PreToolUse");
    let p = path_for(dir.path(), "ses-1");
    write_atomic(&p, &file).unwrap();

    let ev = wait_for(
        &rx,
        Duration::from_secs(3),
        |e| matches!(e, StatusEvent::Changed(path) if path.file_stem().and_then(|s| s.to_str()) == Some("ses-1")),
    );
    assert!(ev.is_some(), "did not receive Changed event for ses-1");
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn watcher_emits_removed_on_delete() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    let dir = tempfile::TempDir::new().unwrap();
    let (rx, _watcher) = spawn_status_watcher(dir.path().to_path_buf());

    std::thread::sleep(Duration::from_millis(150));

    let file = StatusFile::new_hook("ses-2", "/tmp/y", SessionStatus::Idle, "Stop");
    let p = path_for(dir.path(), "ses-2");
    write_atomic(&p, &file).unwrap();

    // Drain the create/modify burst.
    std::thread::sleep(Duration::from_millis(150));
    while rx.try_recv().is_ok() {}

    std::fs::remove_file(&p).unwrap();

    let ev = wait_for(
        &rx,
        Duration::from_secs(3),
        |e| matches!(e, StatusEvent::Removed { key, .. } if key == "ses-2"),
    );
    assert!(ev.is_some(), "did not receive Removed event for ses-2");
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn non_json_files_are_ignored() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    let dir = tempfile::TempDir::new().unwrap();
    let (rx, _watcher) = spawn_status_watcher(dir.path().to_path_buf());
    std::thread::sleep(Duration::from_millis(150));

    std::fs::write(dir.path().join("readme.txt"), "noise").unwrap();
    std::fs::write(dir.path().join("config.toml"), "noise").unwrap();

    // Brief settling period; we should NOT receive any events.
    std::thread::sleep(Duration::from_millis(300));
    if let Ok(ev) = rx.try_recv() {
        panic!("expected no events for non-json files; got {ev:?}");
    }
}
