//! Pure parsing of GitHub `releases/latest` JSON payloads into `ReleaseInfo`.
//!
//! No networking happens here — callers fetch the JSON body themselves and
//! pass it to `parse_release`.

use crate::UpdateError;
use serde::Deserialize;

use crate::verify::CHECKSUMS_ASSET;

/// A parsed, newer-than-current release ready to be downloaded and installed.
#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub version: semver::Version,
    /// The original release tag, e.g. `"v0.3.0"`.
    pub tag: String,
    /// The `browser_download_url` of this platform's package.
    pub asset_url: String,
    /// The package's file name — the key the checksums list it under.
    pub asset_name: String,
    /// The `browser_download_url` of the release's checksums file.
    pub checksums_url: String,
    /// The release body/notes, verbatim.
    pub notes: String,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// Strip a leading `v` from a release tag before semver parsing.
fn normalize_tag(tag: &str) -> &str {
    tag.strip_prefix('v').unwrap_or(tag)
}

/// How this platform's package ends. `None` where daruda publishes none —
/// there is nothing to offer, which is not the same fact as being current.
///
/// A suffix rather than a whole name: the release workflow spells the version
/// into the file, and matching it here would repeat what the tag already says.
pub fn asset_suffix() -> Option<&'static str> {
    asset_suffix_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// [`asset_suffix`] with the host as a value, so every answer is checked
/// from any one host. Kept next to `.github/workflows/release.yml`, which is
/// what actually names these files; an arch it does not build gets `None`.
fn asset_suffix_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", _) => Some(".dmg"),
        ("windows", "x86_64") => Some("-windows-x86_64.zip"),
        ("windows", "aarch64") => Some("-windows-aarch64.zip"),
        // The tar.gz rather than the .deb: Linux is announced, not replaced.
        ("linux", "x86_64") => Some("-linux-x86_64.tar.gz"),
        _ => None,
    }
}

/// The NSIS setup that replaces an installer-owned Windows deployment. Only
/// Windows ships one, so the OS is implied; `None` for an arch without one.
pub fn installer_asset_suffix() -> Option<&'static str> {
    installer_asset_suffix_for(std::env::consts::ARCH)
}

fn installer_asset_suffix_for(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("-windows-x86_64-setup.exe"),
        "aarch64" => Some("-windows-aarch64-setup.exe"),
        _ => None,
    }
}

/// Parse a GitHub `releases/latest` JSON payload.
///
/// Returns `Ok(Some(info))` if the release version is strictly newer than
/// `current`, `Ok(None)` if it's a prerelease/draft or equal to or older than
/// `current`, and `Err(..)` if the JSON is malformed, the tag isn't a valid
/// semver version, or the release carries no package for this platform.
///
/// Prereleases and drafts are rejected here regardless of endpoint, so callers
/// don't have to rely on `/releases/latest` (which already excludes them) to
/// avoid surfacing e.g. a `0.3.0-beta` as a newer stable release.
pub fn parse_release(
    json: &str,
    current: &semver::Version,
) -> Result<Option<ReleaseInfo>, UpdateError> {
    let suffix = asset_suffix().ok_or(UpdateError::NoPackageForPlatform(std::env::consts::OS))?;
    parse_release_with_suffix(json, current, suffix)
}

/// [`parse_release`] against a named package suffix, so a platform's
/// selection is checked without being run on it.
pub fn parse_release_with_suffix(
    json: &str,
    current: &semver::Version,
    suffix: &'static str,
) -> Result<Option<ReleaseInfo>, UpdateError> {
    let release: GithubRelease =
        serde_json::from_str(json).map_err(|e| UpdateError::Parse(e.to_string()))?;

    if release.prerelease || release.draft {
        return Ok(None);
    }

    let version = semver::Version::parse(normalize_tag(&release.tag_name))
        .map_err(|e| UpdateError::Parse(e.to_string()))?;

    if version <= *current {
        return Ok(None);
    }

    let package = release
        .assets
        .iter()
        .find(|asset| asset.name.to_lowercase().ends_with(suffix))
        .ok_or(UpdateError::NoAssetForPlatform(suffix))?;
    // A package that cannot be verified is not offered at all.
    let checksums = release
        .assets
        .iter()
        .find(|asset| asset.name == CHECKSUMS_ASSET)
        .ok_or(UpdateError::NoChecksums(CHECKSUMS_ASSET))?;

    Ok(Some(ReleaseInfo {
        version,
        tag: release.tag_name,
        asset_url: package.browser_download_url.clone(),
        asset_name: package.name.clone(),
        checksums_url: checksums.browser_download_url.clone(),
        notes: release.body.unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests;
