use std::fs;

use super::*;

fn install(root: &Path, relative: &str, manifest: &serde_json::Value) {
    let package = root.join(relative);
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join(MANIFEST), manifest.to_string()).unwrap();
}

fn host_package(parent: &str) -> String {
    let (os, arch) = crate::node::node_platform().unwrap();
    format!("{parent}-{os}-{arch}")
}

#[test]
fn resolves_like_node_without_leaving_the_installation() {
    // Rows: where npm placed the package, and whether a lookup from the SDK
    // package inside `root` must find it.
    let cases = [
        (
            "root/node_modules/@sdk/native-x",
            true,
            "hoisted to the root",
        ),
        (
            "root/node_modules/@sdk/core/node_modules/@sdk/native-x",
            true,
            "nested under the requesting package",
        ),
        (
            "root/node_modules/@sdk/node_modules/@sdk/native-x",
            true,
            "under the scope directory, which Node also searches",
        ),
        (
            "node_modules/@sdk/native-x",
            false,
            "above the installation root",
        ),
        (
            "root/node_modules/node_modules/@sdk/native-x",
            false,
            "below a directory named node_modules, which Node skips",
        ),
    ];
    for (placed, found, label) in cases {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("root");
        let from = root.join("node_modules/@sdk/core");
        fs::create_dir_all(&from).unwrap();
        install(base.path(), placed, &serde_json::json!({}));
        assert_eq!(
            resolve(&from, &root, "@sdk/native-x").is_some(),
            found,
            "{label}"
        );
    }
}

#[test]
fn a_directory_without_a_manifest_is_not_installed() {
    let root = tempfile::tempdir().unwrap();
    let from = root.path().join("node_modules/@sdk/core");
    fs::create_dir_all(&from).unwrap();
    fs::create_dir_all(root.path().join("node_modules/@sdk/native-x")).unwrap();
    assert!(resolve(&from, root.path(), "@sdk/native-x").is_none());
}

#[test]
fn platform_packages_come_from_the_declared_optional_dependencies() {
    let claude = serde_json::json!({ "optionalDependencies": {
        "@sdk/core-linux-x64": "1", "@sdk/core-linux-x64-musl": "1",
        "@sdk/core-linux-arm64": "1", "@sdk/core-darwin-x64": "1",
    }});
    // Codex declares npm aliases; only the key names the installed directory.
    let aliased = serde_json::json!({ "optionalDependencies": {
        "@sdk/core-darwin-arm64": "npm:@sdk/core@1.0.0-darwin-arm64",
    }});
    let cases = [
        (
            &claude,
            "linux",
            "x64",
            vec!["@sdk/core-linux-x64", "@sdk/core-linux-x64-musl"],
            "glibc and musl builds both satisfy Linux",
        ),
        (
            &claude,
            "darwin",
            "x64",
            vec!["@sdk/core-darwin-x64"],
            "one build",
        ),
        (&claude, "win32", "x64", vec![], "platform not published"),
        (
            &aliased,
            "darwin",
            "arm64",
            vec!["@sdk/core-darwin-arm64"],
            "aliased build",
        ),
        (
            &serde_json::json!({}),
            "darwin",
            "arm64",
            vec![],
            "no optional dependencies",
        ),
    ];
    for (manifest, os, arch, expected, label) in cases {
        let mut found = platform_packages(manifest, os, arch);
        found.sort_unstable();
        assert_eq!(found, expected, "{label}");
    }
}

#[test]
fn verifies_only_what_the_parent_declares_for_this_platform() {
    let adapter_package = "node_modules/@acp/adapter";
    let declared = serde_json::json!({
        "optionalDependencies": { host_package("@sdk/core"): "1" }
    });
    let elsewhere = serde_json::json!({
        "optionalDependencies": { "@sdk/core-plan9-mips": "1" }
    });
    // Rows: the parent's manifest (None: not installed), whether the host
    // package is on disk, and whether verification passes.
    let cases = [
        (
            None,
            false,
            true,
            "parent gone: the adapter's own error explains",
        ),
        (
            Some(&elsewhere),
            false,
            true,
            "nothing declared for this platform",
        ),
        (Some(&declared), true, true, "declared and installed"),
        (Some(&declared), false, false, "declared but dropped by npm"),
    ];
    for (parent, installed, passes, label) in cases {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(adapter_package)).unwrap();
        if let Some(manifest) = parent {
            install(root.path(), "node_modules/@sdk/core", manifest);
        }
        if installed {
            let package = format!("node_modules/{}", host_package("@sdk/core"));
            install(root.path(), &package, &serde_json::json!({}));
        }
        let result = verify("@sdk/core", &root.path().join(adapter_package), root.path());
        assert_eq!(result.is_ok(), passes, "{label}");
        if let Err(error) = result {
            let error = error.downcast_ref::<PreparationError>().unwrap();
            assert_eq!(error.kind, PreparationKind::Network, "{label}");
            assert!(
                error.detail.contains(&host_package("@sdk/core")),
                "{label}: {}",
                error.detail
            );
        }
    }
}
