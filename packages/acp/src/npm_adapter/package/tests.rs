use super::*;

fn adapter() -> NpmAdapter {
    NpmAdapter::parse("npx -y @agentclientprotocol/claude-agent-acp@1.2.3").unwrap()
}

fn fixture(root: &Path, version: &str, bin: &str) -> PathBuf {
    let package = root.join(NODE_MODULES).join(adapter().name);
    fs::create_dir_all(package.join("dist")).unwrap();
    fs::write(
        package.join(MANIFEST),
        serde_json::to_vec(&serde_json::json!({
            "name": adapter().name, "version": version, "bin": {"claude-agent-acp": bin}
        }))
        .unwrap(),
    )
    .unwrap();
    let entry = package.join("dist/index.js");
    fs::write(&entry, "console.log('ready')").unwrap();
    let parent = serde_json::json!({ "optionalDependencies": { platform_package(): "1.0.0" } });
    for (dependency, manifest) in [
        (adapter().native.to_owned(), parent.to_string()),
        (platform_package(), "{}".to_owned()),
    ] {
        let dependency = root.join(NODE_MODULES).join(dependency);
        fs::create_dir_all(&dependency).unwrap();
        fs::write(dependency.join(MANIFEST), manifest).unwrap();
    }
    entry
}

/// The SDK's optional dependency npm installs for the host platform.
fn platform_package() -> String {
    let (os, arch) = crate::node::node_platform().unwrap();
    format!("{}-{os}-{arch}", adapter().native)
}

/// The state npm leaves after a failed optional download: success, minus one package.
fn drop_platform_package(root: &Path) {
    fs::remove_dir_all(root.join(NODE_MODULES).join(platform_package())).unwrap();
}

#[test]
fn publishes_once_and_reuses_a_readable_non_executable_entry() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("version");
    let entry = install_at(
        &adapter(),
        "1.2.3",
        &dest,
        &PreparationContext::default(),
        |staging| {
            let entry = fixture(staging, "1.2.3", "dist/index.js");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(entry, fs::Permissions::from_mode(0o644)).unwrap();
            }
            // Executability is a mode bit only on unix; elsewhere the entry is
            // already what the test wants it to be.
            #[cfg(not(unix))]
            let _ = entry;
            assert!(!dest.exists());
            Ok(())
        },
    )
    .unwrap();
    assert!(entry.is_file());
    assert_eq!(
        install_at(
            &adapter(),
            "1.2.3",
            &dest,
            &PreparationContext::default(),
            |_| panic!("warm installation must not run npm")
        )
        .unwrap(),
        entry
    );
}

#[test]
fn failed_install_never_publishes_a_partial_tree() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("version");
    assert!(
        install_at(
            &adapter(),
            "1.2.3",
            &dest,
            &PreparationContext::default(),
            |staging| {
                fixture(staging, "1.2.3", "dist/missing.js");
                Ok(())
            }
        )
        .is_err()
    );
    assert!(!dest.exists());
}

#[test]
fn damaged_cache_is_reinstalled_without_deleting_the_old_tree() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("version");
    fixture(&dest, "wrong", "dist/index.js");
    install_at(
        &adapter(),
        "1.2.3",
        &dest,
        &PreparationContext::default(),
        |staging| {
            fixture(staging, "1.2.3", "dist/index.js");
            Ok(())
        },
    )
    .unwrap();
    assert!(fs::read_dir(root.path()).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".invalid-")
    }));
}

#[test]
fn staging_without_its_platform_package_is_retryable_and_never_published() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("version");
    let error = install_at(
        &adapter(),
        "1.2.3",
        &dest,
        &PreparationContext::default(),
        |staging| {
            fixture(staging, "1.2.3", "dist/index.js");
            drop_platform_package(staging);
            Ok(())
        },
    )
    .unwrap_err();
    let error = PreparationError::from(error);
    assert_eq!(error.kind, PreparationKind::Network);
    assert!(
        error.detail.contains(&platform_package()),
        "{}",
        error.detail
    );
    assert!(!dest.exists());
}

#[test]
fn published_installation_missing_its_platform_package_is_reinstalled() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("version");
    fixture(&dest, "1.2.3", "dist/index.js");
    drop_platform_package(&dest);
    install_at(
        &adapter(),
        "1.2.3",
        &dest,
        &PreparationContext::default(),
        |staging| {
            fixture(staging, "1.2.3", "dist/index.js");
            Ok(())
        },
    )
    .unwrap();
    assert!(validate_entry(&adapter(), "1.2.3", &dest).is_ok());
    assert!(fs::read_dir(root.path()).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".invalid-")
    }));
}

#[test]
fn missing_platform_package_falls_back_to_the_last_verified_version() {
    let root = tempfile::tempdir().unwrap();
    let receipt = root.path().join("selector");
    let destination = |version: &str| root.path().join(version);
    fixture(&destination("1.2.3"), "1.2.3", "dist/index.js");
    cache::write_receipt(&receipt, "1.2.3").unwrap();
    let notices = std::cell::RefCell::new(Vec::new());
    let notice = |text: &str| notices.borrow_mut().push(text.to_owned());
    let context = PreparationContext::new(&|| false, &notice);
    let installed = prepare_or_cached(&adapter(), &receipt, &destination, &context, || {
        install_at(
            &adapter(),
            "1.2.4",
            &destination("1.2.4"),
            &context,
            |staging| {
                fixture(staging, "1.2.4", "dist/index.js");
                drop_platform_package(staging);
                Ok(())
            },
        )?;
        Ok("1.2.4".to_owned())
    })
    .unwrap();
    // The entry is canonical; macOS temporary directories sit behind a symlink.
    let verified = daruda_core::path::canonicalize(destination("1.2.3")).unwrap();
    assert!(installed.entry.starts_with(verified));
    assert!(notices.borrow()[0].contains(&platform_package()));
    assert_eq!(fs::read_to_string(receipt).unwrap(), "1.2.3");
}

#[test]
fn rejects_wrong_identity_non_js_and_escaping_entries() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path(), "1.2.4", "dist/index.js");
    assert!(validate_entry(&adapter(), "1.2.3", root.path()).is_err());
    let entry = fixture(root.path(), "1.2.3", "dist/native");
    fs::rename(&entry, entry.with_file_name("native")).unwrap();
    assert!(validate_entry(&adapter(), "1.2.3", root.path()).is_err());
    #[cfg(unix)]
    {
        let entry = fixture(root.path(), "1.2.3", "dist/escape.js");
        std::os::unix::fs::symlink("/etc/passwd", entry.with_file_name("escape.js")).unwrap();
        assert!(validate_entry(&adapter(), "1.2.3", root.path()).is_err());
    }
}

#[test]
fn resolves_tags_and_ranges_to_concrete_versions() {
    assert_eq!(resolved_version("\"1.2.3\"").unwrap(), "1.2.3");
    assert_eq!(
        resolved_version("[\"1.9.0\",\"1.10.0\"]").unwrap(),
        "1.10.0"
    );
    assert!(resolved_version("{}").is_err());
}

#[test]
fn network_failure_reuses_only_a_valid_recorded_installation() {
    let root = tempfile::tempdir().unwrap();
    let receipt = root.path().join("selector");
    let destination = |version: &str| root.path().join(version);
    fixture(&destination("1.2.3"), "1.2.3", "dist/index.js");
    cache::write_receipt(&receipt, "1.2.3").unwrap();
    let notices = std::cell::RefCell::new(Vec::new());
    let notice = |text: &str| notices.borrow_mut().push(text.to_owned());
    let context = PreparationContext::new(&|| false, &notice);
    let installed = prepare_or_cached(&adapter(), &receipt, &destination, &context, || {
        Err(PreparationError::new(
            PreparationKind::Network,
            "registry offline",
        ))
    })
    .unwrap();
    assert!(installed.entry.is_file());
    assert!(notices.borrow()[0].contains("1.2.3"));
    assert!(
        cache::exclusive_lease(&destination("1.2.3"))
            .unwrap()
            .is_none()
    );
    drop(installed);
    fs::remove_file(
        destination("1.2.3")
            .join(NODE_MODULES)
            .join(adapter().name)
            .join("dist/index.js"),
    )
    .unwrap();
    assert!(
        prepare_or_cached(&adapter(), &receipt, &destination, &context, || Err(
            PreparationError::new(PreparationKind::Network, "offline")
        ))
        .is_err()
    );
}

#[test]
fn cancellation_integrity_and_invalid_versions_never_fall_back() {
    let root = tempfile::tempdir().unwrap();
    let receipt = root.path().join("selector");
    let destination = |version: &str| root.path().join(version);
    fixture(&destination("1.2.3"), "1.2.3", "dist/index.js");
    cache::write_receipt(&receipt, "1.2.3").unwrap();
    for kind in [
        PreparationKind::Canceled,
        PreparationKind::Integrity,
        PreparationKind::Configuration,
        PreparationKind::InvalidPackage,
    ] {
        let result = prepare_or_cached(
            &adapter(),
            &receipt,
            &destination,
            &PreparationContext::default(),
            || Err(PreparationError::new(kind, "failed")),
        );
        assert!(matches!(result, Err(error) if error.kind == kind));
    }
    assert_eq!(fs::read_to_string(receipt).unwrap(), "1.2.3");
}

#[test]
fn refuses_to_replace_a_damaged_installation_that_is_still_in_use() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("version");
    fixture(&dest, "wrong", "dist/index.js");
    let _lease = InstallationLease::acquire(&dest).unwrap();
    let error = install_at(
        &adapter(),
        "1.2.3",
        &dest,
        &PreparationContext::default(),
        |staging| {
            fixture(staging, "1.2.3", "dist/index.js");
            Ok(())
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("still in use"));
    assert!(dest.is_dir());
}
