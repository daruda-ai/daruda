use super::*;
use std::fs;
use std::time::Instant;

/// Convenience wrapper used by every test below — give all three
/// scope arguments at once and a default empty plugin path so a
/// test only has to think about the scopes it actually exercises.
fn spawn_test(
    project: Option<PathBuf>,
    personal: PathBuf,
) -> (
    mpsc::Receiver<SkillsEvent>,
    SkillsWatcherHandle,
    tempfile::TempDir,
) {
    let plugin_tmp = tempfile::tempdir().unwrap();
    let plugin_cache = plugin_tmp.path().join("missing-plugin-cache");
    let (events_rx, handle) = spawn(project, personal, plugin_cache);
    // Hold `plugin_tmp` so the empty plugin tree it lives under
    // outlives the watcher.
    (events_rx, handle, plugin_tmp)
}

fn drain(rx: &mpsc::Receiver<SkillsEvent>, deadline: Duration) -> Vec<SkillsEvent> {
    let mut events = Vec::new();
    let start = Instant::now();
    while start.elapsed() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(50)) {
            events.push(ev);
        }
    }
    events
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn spawn_emits_event_when_skill_md_appears_under_personal() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    let tmp = tempfile::tempdir().unwrap();
    let personal = tmp.path().to_path_buf();
    // Watcher only subscribes to existing dirs — fixture must
    // create the personal root first.
    fs::create_dir_all(&personal).unwrap();
    let (events_rx, handle, _plugin_tmp) = spawn_test(None, personal.clone());
    std::thread::sleep(Duration::from_millis(250));

    let dir = personal.join("test-skill");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), "---\nname: test\n---\n").unwrap();

    let events = drain(&events_rx, Duration::from_millis(1500));
    assert!(
        events.contains(&SkillsEvent::Reloaded(SkillScope::Personal)),
        "expected personal-scope reload, got: {events:?}"
    );

    drop(handle);
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn spawn_with_project_dir_routes_each_scope_correctly() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    let project_root = tempfile::tempdir().unwrap();
    let personal_root = tempfile::tempdir().unwrap();
    let project = project_root.path().to_path_buf();
    let personal = personal_root.path().to_path_buf();

    let (events_rx, handle, _plugin_tmp) = spawn_test(Some(project.clone()), personal.clone());
    std::thread::sleep(Duration::from_millis(250));

    let pdir = personal.join("p-skill");
    fs::create_dir_all(&pdir).unwrap();
    fs::write(pdir.join("SKILL.md"), "x").unwrap();

    let proj_skill = project.join("proj-skill");
    fs::create_dir_all(&proj_skill).unwrap();
    fs::write(proj_skill.join("SKILL.md"), "x").unwrap();

    let events = drain(&events_rx, Duration::from_millis(2000));
    assert!(
        events.contains(&SkillsEvent::Reloaded(SkillScope::Personal)),
        "events: {events:?}",
    );
    assert!(
        events.contains(&SkillsEvent::Reloaded(SkillScope::Project)),
        "events: {events:?}",
    );

    drop(handle);
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn debounce_collapses_burst_to_one_event() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    let tmp = tempfile::tempdir().unwrap();
    let personal = tmp.path().to_path_buf();
    fs::create_dir_all(&personal).unwrap();
    let (events_rx, handle, _plugin_tmp) = spawn_test(None, personal.clone());
    std::thread::sleep(Duration::from_millis(250));

    let dir = personal.join("burst");
    fs::create_dir_all(&dir).unwrap();
    for i in 0..5 {
        fs::write(dir.join(format!("file-{i}.txt")), "x").unwrap();
    }

    let events = drain(&events_rx, Duration::from_millis(1000));
    let personal_count = events
        .iter()
        .filter(|e| **e == SkillsEvent::Reloaded(SkillScope::Personal))
        .count();
    // Burst of ≥5 fs writes should collapse into a small handful
    // (≤3) of debounced events, not one-per-write.
    assert!(
        personal_count <= 3,
        "got {personal_count} events: {events:?}"
    );
    assert!(personal_count >= 1, "expected at least one event");

    drop(handle);
}

#[test]
fn nearest_existing_ancestor_returns_self_when_target_exists() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let result = nearest_existing_ancestor(&dir, 2).unwrap();
    assert_eq!(result, dir);
}

#[test]
fn nearest_existing_ancestor_walks_up_when_target_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("missing").join("skills");
    let result = nearest_existing_ancestor(&target, 2).unwrap();
    assert_eq!(result, tmp.path());
}

#[test]
fn nearest_existing_ancestor_respects_ascend_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("a").join("b").join("c");
    // Only allow ascending one level — `a` and `b` and the
    // tempdir all don't exist at `target`'s depth, so the first
    // ascend lands on `tmp.path()/a/b`, which doesn't exist
    // either, and we run out of hops.
    assert!(nearest_existing_ancestor(&target, 1).is_none());
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn watcher_subscribes_via_parent_when_skills_dir_missing() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    // Personal root doesn't have a `skills/` subdir yet, but the
    // user creates one through an external editor mid-session.
    // Without the parent-fallback the watcher would never see it.
    let tmp = tempfile::tempdir().unwrap();
    let personal_root = tmp.path().to_path_buf();
    let personal_skills = personal_root.join("skills");
    // `personal_root` exists; `personal_skills` does not yet.
    let (events_rx, handle, _plugin_tmp) = spawn_test(None, personal_skills.clone());
    std::thread::sleep(Duration::from_millis(250));

    // Now the user externally creates the skills dir + a file.
    fs::create_dir_all(&personal_skills).unwrap();
    let dir = personal_skills.join("late-arrival");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), "---\nname: late\n---\n").unwrap();

    let events = drain(&events_rx, Duration::from_millis(2000));
    assert!(
        events.contains(&SkillsEvent::Reloaded(SkillScope::Personal)),
        "expected fallback watcher to fire, got: {events:?}"
    );

    drop(handle);
}

#[test]
#[ignore = "FSEvents-dependent — run via `cargo test --ignored`"]
fn handle_drop_terminates_threads_cleanly() {
    let _g = crate::hooks::tests_common::fsevent_serial();
    // No assertion on threads (Rust gives no JoinHandle by default
    // here), but exercise the drop path so a leaked handle would
    // surface as a hung test rather than silently passing.
    let tmp = tempfile::tempdir().unwrap();
    let personal = tmp.path().to_path_buf();
    fs::create_dir_all(&personal).unwrap();
    let (events_rx, handle, _plugin_tmp) = spawn_test(None, personal);
    std::thread::sleep(Duration::from_millis(50));
    drop(handle);
    // After the handle drops, the FSEvent thread shuts the watcher
    // down, the raw channel disconnects, and the debounce thread
    // exits. The events receiver should disconnect within a few
    // hundred ms.
    let start = Instant::now();
    let mut disconnected = false;
    while start.elapsed() < Duration::from_secs(2) {
        match events_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                disconnected = true;
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    assert!(disconnected, "events channel never disconnected after drop");
}
