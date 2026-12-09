use super::*;

#[test]
fn default_catalog_is_loaded_and_watches_external_installations() {
    let _serial = crate::hooks::tests_common::fsevent_serial();
    let home = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    let skill = external.path().join("skills/sample/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(&skill, "---\nname: sample\n---\nOriginal").unwrap();
    let manifest = serde_json::json!({"version": 2, "plugins": {"example@market": [{"scope": "user", "installPath": external.path(), "version": "1"}]}});
    std::fs::write(
        home.path().join("installed_plugins.json"),
        manifest.to_string(),
    )
    .unwrap();
    let (watch, plugins, _) = snapshot(
        home.path(),
        &home.path().join("personal"),
        &home.path().join("themes"),
    );
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].name, "example:sample");
    std::fs::write(&skill, "---\nname: updated\n---\nChanged").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !watch.changed() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (_, plugins, _) = snapshot(
        home.path(),
        &home.path().join("personal"),
        &home.path().join("themes"),
    );
    assert_eq!(plugins[0].name, "example:updated");
}
#[test]
fn status_packages_are_watched_and_disappear_after_uninstall() {
    let _serial = crate::hooks::tests_common::fsevent_serial();
    let root = tempfile::tempdir().unwrap();
    let plugin = tempfile::tempdir().unwrap();
    let user = root.path().join("themes");
    let package = plugin.path().join("daruda/status-icon-themes/example");
    std::fs::create_dir_all(&package).unwrap();
    let theme = package.join("theme.json");
    let spec = serde_json::json!({"version":1,"id":"example","name":"Example","states":{"working":{"colors":{"dark":"#abcdef","light":"#123456"}}}});
    std::fs::write(&theme, spec.to_string()).unwrap();
    let manifest_path = root.path().join("installed_plugins.json");
    let manifest = serde_json::json!({"plugins":{"example@market":[{"scope":"user","installPath":plugin.path()}]}});
    std::fs::write(&manifest_path, manifest.to_string()).unwrap();
    let (watch, _, catalog) = snapshot(root.path(), &root.path().join("personal"), &user);
    assert!(catalog.themes.contains_key("plugin/example@market/example"));
    let mut changed = spec;
    changed["name"] = "Changed".into();
    std::fs::write(&theme, changed.to_string()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !watch.changed() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (_, _, changed) = snapshot(root.path(), &root.path().join("personal"), &user);
    assert_eq!(
        changed.themes["plugin/example@market/example"].name,
        "Changed"
    );
    std::fs::write(&manifest_path, r#"{"plugins":{}}"#).unwrap();
    let (_, _, removed) = snapshot(root.path(), &root.path().join("personal"), &user);
    assert!(!removed.themes.contains_key("plugin/example@market/example"));
    assert!(removed.themes.contains_key("builtin/cats"));
    let (watch, _, _) = snapshot(root.path(), &root.path().join("personal"), &user);
    std::fs::create_dir_all(user.join("personal")).unwrap();
    std::fs::write(user.join("personal/theme.json"), r##"{"version":1,"id":"personal","name":"Personal","states":{"idle":{"colors":{"dark":"#abcdef","light":"#123456"}}}}"##).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !watch.changed() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (_, _, added) = snapshot(root.path(), &root.path().join("personal"), &user);
    assert!(added.themes.contains_key("user/personal"));
}
