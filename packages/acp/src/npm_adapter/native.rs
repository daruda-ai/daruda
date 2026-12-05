//! Presence of the platform package that carries an adapter's native CLI.
//!
//! Both supported adapters run a native CLI that a dependency ships as one
//! optional dependency per platform. npm drops an optional dependency whose
//! download or extraction fails and still exits 0 with a success report, so an
//! installation can hold a valid JS entry yet be unable to start any session.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::package::{MANIFEST, NODE_MODULES};
use crate::preparation::{PreparationError, PreparationKind};

/// Check that the host platform package `parent` declares is installed,
/// resolving both from `adapter_package` like Node, within `root`.
pub(super) fn verify(parent: &str, adapter_package: &Path, root: &Path) -> anyhow::Result<()> {
    // Expectations come from what npm was asked to install. A parent that is
    // gone or lists nothing for this platform leaves the adapter's own startup
    // error to explain itself rather than failing every preparation here.
    let Some(parent) = resolve(adapter_package, root, parent) else {
        return Ok(());
    };
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(parent.join(MANIFEST))?)?;
    let (os, arch) = crate::node::node_platform()?;
    let expected = platform_packages(&manifest, os, arch);
    if expected.is_empty()
        || expected
            .iter()
            .any(|name| resolve(&parent, root, name).is_some())
    {
        return Ok(());
    }
    // npm hides why it dropped the package; a failed download is the observed
    // cause, and retrying (or the last verified version) is what recovers.
    Err(PreparationError::new(
        PreparationKind::Network,
        format!(
            "npm finished without the platform package {} (npm skips an optional \
             dependency whose download or extraction fails)",
            expected.join(" or ")
        ),
    )
    .into())
}

/// Optional dependencies named for `<os>-<arch>` in Node's terms. Linux may
/// add a `-musl` build; the adapter starts with either, so either satisfies.
fn platform_packages<'a>(manifest: &'a serde_json::Value, os: &str, arch: &str) -> Vec<&'a str> {
    let platform = format!("-{os}-{arch}");
    let musl = format!("{platform}-musl");
    manifest["optionalDependencies"]
        .as_object()
        .into_iter()
        .flat_map(|dependencies| dependencies.keys())
        .map(String::as_str)
        .filter(|name| name.ends_with(&platform) || name.ends_with(&musl))
        .collect()
}

/// Node's lookup: `<dir>/node_modules/<name>` for `from` and each ancestor,
/// skipping directories that are themselves named `node_modules`.
fn resolve(from: &Path, root: &Path, name: &str) -> Option<PathBuf> {
    from.ancestors()
        .take_while(|dir| dir.starts_with(root))
        .filter(|dir| dir.file_name() != Some(OsStr::new(NODE_MODULES)))
        .map(|dir| dir.join(NODE_MODULES).join(name))
        // Platform packages may be npm aliases whose manifest names the parent
        // package, so presence is the manifest file, not its `name`.
        .find(|package| package.join(MANIFEST).is_file())
}

#[cfg(test)]
mod tests;
