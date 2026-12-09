use super::*;

#[test]
fn installer_and_portable_assets_are_selected_independently() {
    let json = r#"{"tag_name":"v0.3.0","assets":[
            {"name":"daruda-0.3.0-windows-x86_64.zip","browser_download_url":"https://github.com/portable"},
            {"name":"daruda-0.3.0-windows-x86_64-setup.exe","browser_download_url":"https://github.com/installer"},
            {"name":"SHA256SUMS.txt","browser_download_url":"https://github.com/checksums"}
        ]}"#;
    let current = semver::Version::new(0, 2, 0);
    let installed = parse_release_with_suffix(json, &current, "-windows-x86_64-setup.exe")
        .unwrap()
        .unwrap();
    let portable = parse_release_with_suffix(json, &current, "-windows-x86_64.zip")
        .unwrap()
        .unwrap();
    assert_eq!(installed.asset_url, "https://github.com/installer");
    assert_eq!(portable.asset_url, "https://github.com/portable");
}

const RELEASE_JSON: &str = "{\
        \"tag_name\": \"v0.3.0\",\
        \"body\": \"## Changes\\n- fixed things\",\
        \"assets\": [\
            { \"name\": \"daruda-0.3.0.dmg\", \"browser_download_url\": \"https://github.com/daruda-ai/daruda/releases/download/v0.3.0/daruda-0.3.0.dmg\" },\
            { \"name\": \"something-else.txt\", \"browser_download_url\": \"https://example.com/other\" },\
            { \"name\": \"SHA256SUMS.txt\", \"browser_download_url\": \"https://github.com/daruda-ai/daruda/releases/download/v0.3.0/SHA256SUMS.txt\" }\
        ]\
    }";

/// A real release carries every platform's package. Picking by suffix is
/// the whole mechanism: before it, every platform took the `.dmg`.
const ALL_PACKAGES_JSON: &str = "{\
        \"tag_name\": \"v0.3.0\",\
        \"assets\": [\
            { \"name\": \"daruda-0.3.0.dmg\", \"browser_download_url\": \"https://github.com/d/mac\" },\
            { \"name\": \"daruda-0.3.0-windows-x86_64.zip\", \"browser_download_url\": \"https://github.com/d/win\" },\
            { \"name\": \"daruda-0.3.0-linux-x86_64.tar.gz\", \"browser_download_url\": \"https://github.com/d/linux\" },\
            { \"name\": \"daruda-0.3.0-linux-x86_64.deb\", \"browser_download_url\": \"https://github.com/d/deb\" },\
            { \"name\": \"SHA256SUMS.txt\", \"browser_download_url\": \"https://github.com/d/sums\" }\
        ]\
    }";

fn url_for(os: &str) -> Result<String, UpdateError> {
    let current = semver::Version::parse("0.2.0").unwrap();
    let suffix = asset_suffix_for(os, "x86_64").ok_or(UpdateError::NoPackageForPlatform("test"))?;
    Ok(
        parse_release_with_suffix(ALL_PACKAGES_JSON, &current, suffix)
            .unwrap()
            .unwrap()
            .asset_url,
    )
}

#[test]
fn each_platform_takes_its_own_package() {
    assert_eq!(url_for("macos").unwrap(), "https://github.com/d/mac");
    assert_eq!(url_for("windows").unwrap(), "https://github.com/d/win");
    assert_eq!(url_for("linux").unwrap(), "https://github.com/d/linux");
}

/// No package is published for this platform, and saying "up to date"
/// would be a different claim than "there is nothing here for you".
#[test]
fn a_platform_with_no_package_is_refused_not_called_current() {
    assert!(matches!(
        url_for("freebsd"),
        Err(UpdateError::NoPackageForPlatform(_))
    ));
    assert_eq!(asset_suffix_for("freebsd", "x86_64"), None);
}

/// Linux builds only x86_64; an arm64 build offered the x86_64 package
/// would install something it cannot run.
#[test]
fn an_arch_without_a_package_is_not_offered_another() {
    assert_eq!(asset_suffix_for("linux", "aarch64"), None);
    assert_eq!(asset_suffix_for("macos", "aarch64"), Some(".dmg"));
}

/// Both Windows arches ship, and neither may take the other's package:
/// the suffixes share no ending, so a release missing one is an error.
#[test]
fn each_windows_arch_takes_its_own_packages() {
    let json = r#"{"tag_name":"v0.3.0","assets":[
            {"name":"daruda-0.3.0-windows-x86_64.zip","browser_download_url":"https://github.com/x64"},
            {"name":"daruda-0.3.0-windows-x86_64-setup.exe","browser_download_url":"https://github.com/x64-setup"},
            {"name":"daruda-0.3.0-windows-aarch64.zip","browser_download_url":"https://github.com/arm64"},
            {"name":"daruda-0.3.0-windows-aarch64-setup.exe","browser_download_url":"https://github.com/arm64-setup"},
            {"name":"SHA256SUMS.txt","browser_download_url":"https://github.com/checksums"}
        ]}"#;
    let current = semver::Version::new(0, 2, 0);
    let url = |suffix: Option<&'static str>| {
        parse_release_with_suffix(json, &current, suffix.unwrap())
            .unwrap()
            .unwrap()
            .asset_url
    };
    assert_eq!(
        url(asset_suffix_for("windows", "x86_64")),
        "https://github.com/x64"
    );
    assert_eq!(
        url(asset_suffix_for("windows", "aarch64")),
        "https://github.com/arm64"
    );
    assert_eq!(
        url(installer_asset_suffix_for("x86_64")),
        "https://github.com/x64-setup"
    );
    assert_eq!(
        url(installer_asset_suffix_for("aarch64")),
        "https://github.com/arm64-setup"
    );
    assert_eq!(installer_asset_suffix_for("riscv64"), None);
}

/// The suffix must not match the other platform's file: `.dmg` and
/// `-windows-x86_64.zip` share no ending, and a release missing one
/// package has to say so rather than hand over the other.
#[test]
fn a_release_missing_this_platforms_package_is_an_error() {
    let current = semver::Version::parse("0.2.0").unwrap();
    let mac_only = "{\"tag_name\": \"v0.3.0\", \"assets\": [\
            { \"name\": \"daruda-0.3.0.dmg\", \"browser_download_url\": \"https://github.com/d/mac\" }]}";

    let result = parse_release_with_suffix(
        mac_only,
        &current,
        asset_suffix_for("windows", "x86_64").unwrap(),
    );

    assert!(matches!(result, Err(UpdateError::NoAssetForPlatform(_))));
}

#[test]
fn selects_dmg_asset_among_multiple() {
    let current = semver::Version::parse("0.2.0").unwrap();
    let info = parse_release_with_suffix(RELEASE_JSON, &current, ".dmg")
        .unwrap()
        .unwrap();
    assert_eq!(
        info.asset_url,
        "https://github.com/daruda-ai/daruda/releases/download/v0.3.0/daruda-0.3.0.dmg"
    );
    assert_eq!(info.asset_name, "daruda-0.3.0.dmg");
    assert_eq!(
        info.checksums_url,
        "https://github.com/daruda-ai/daruda/releases/download/v0.3.0/SHA256SUMS.txt"
    );
    assert_eq!(info.version, semver::Version::parse("0.3.0").unwrap());
    assert_eq!(info.tag, "v0.3.0");
    assert_eq!(info.notes, "## Changes\n- fixed things");
}

#[test]
fn newer_release_returns_some() {
    let current = semver::Version::parse("0.2.0").unwrap();
    let result = parse_release_with_suffix(RELEASE_JSON, &current, ".dmg").unwrap();
    assert!(result.is_some());
}

#[test]
fn an_equal_or_older_release_returns_none() {
    for current in ["0.3.0", "0.4.0"] {
        let current = semver::Version::parse(current).unwrap();
        let result = parse_release_with_suffix(RELEASE_JSON, &current, ".dmg").unwrap();
        assert!(result.is_none(), "current {current}");
    }
}

#[test]
fn no_dmg_asset_errors() {
    let json = r#"{
            "tag_name": "v0.3.0",
            "body": "",
            "assets": [
                { "name": "something-else.txt", "browser_download_url": "https://example.com/other" }
            ]
        }"#;
    let current = semver::Version::parse("0.2.0").unwrap();
    let result = parse_release_with_suffix(json, &current, ".dmg");
    assert!(matches!(
        result,
        Err(UpdateError::NoAssetForPlatform(".dmg"))
    ));
}

/// A package with nothing to verify it against is not offered.
#[test]
fn a_release_without_checksums_is_refused() {
    let json = r#"{
            "tag_name": "v0.3.0",
            "assets": [
                { "name": "daruda-0.3.0.dmg", "browser_download_url": "https://github.com/d/mac" }
            ]
        }"#;
    let current = semver::Version::parse("0.2.0").unwrap();
    let result = parse_release_with_suffix(json, &current, ".dmg");
    assert!(matches!(result, Err(UpdateError::NoChecksums(_))));
}

#[test]
fn unparseable_tag_errors() {
    let json = r#"{
            "tag_name": "garbage",
            "body": "",
            "assets": []
        }"#;
    let current = semver::Version::parse("0.2.0").unwrap();
    let result = parse_release_with_suffix(json, &current, ".dmg");
    assert!(matches!(result, Err(UpdateError::Parse(_))));
}

#[test]
fn prerelease_returns_none_even_when_newer() {
    let json = r#"{
            "tag_name": "v0.9.0",
            "prerelease": true,
            "body": "",
            "assets": [
                { "name": "daruda-0.9.0.dmg", "browser_download_url": "https://github.com/daruda-ai/daruda/releases/download/v0.9.0/daruda-0.9.0.dmg" }
            ]
        }"#;
    let current = semver::Version::parse("0.2.0").unwrap();
    assert!(
        parse_release_with_suffix(json, &current, ".dmg")
            .unwrap()
            .is_none()
    );
}

#[test]
fn draft_returns_none_even_when_newer() {
    let json = r#"{
            "tag_name": "v0.9.0",
            "draft": true,
            "body": "",
            "assets": [
                { "name": "daruda-0.9.0.dmg", "browser_download_url": "https://github.com/daruda-ai/daruda/releases/download/v0.9.0/daruda-0.9.0.dmg" }
            ]
        }"#;
    let current = semver::Version::parse("0.2.0").unwrap();
    assert!(
        parse_release_with_suffix(json, &current, ".dmg")
            .unwrap()
            .is_none()
    );
}

#[test]
fn normalize_tag_strips_leading_v() {
    assert_eq!(normalize_tag("v1.2.3"), "1.2.3");
    assert_eq!(normalize_tag("1.2.3"), "1.2.3");
}
