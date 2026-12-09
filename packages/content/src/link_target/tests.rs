use super::*;

#[test]
fn strips_a_line_or_line_and_column_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diff.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();

    for suffix in [":75", ":75:9"] {
        let link = format!("{}{suffix}", path.display());
        assert_eq!(
            local_path(&link, None),
            Some(LocalPath {
                path: path.clone(),
                line: Some(75)
            }),
            "{suffix}"
        );
    }
}

#[test]
fn keeps_colon_filename_when_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diff.rs:75");
    std::fs::write(&path, "literal colon filename\n").unwrap();

    assert_eq!(
        local_path(path.to_str().unwrap(), None),
        Some(LocalPath { path, line: None })
    );
}

#[test]
fn resolves_relative_path_against_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let subdir = dir.path().join("packages/app/src");
    std::fs::create_dir_all(&subdir).unwrap();
    let path = subdir.join("diff.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();

    assert_eq!(
        local_path("packages/app/src/diff.rs:75", Some(dir.path())),
        Some(LocalPath {
            path,
            line: Some(75)
        })
    );
}

#[test]
fn decodes_file_url() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("with space.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();
    let encoded = url::Url::from_file_path(&path).unwrap();

    assert_eq!(
        local_path(&format!("{encoded}:75"), None),
        Some(LocalPath {
            path,
            line: Some(75)
        })
    );
}

#[test]
fn declines_external_urls_and_anchors() {
    assert_eq!(local_path("https://example.com/a.rs:75", None), None);
    assert_eq!(local_path("mailto:a@example.com", None), None);
    assert_eq!(local_path("#local-heading", None), None);
}

#[test]
fn a_bare_name_is_a_path_only_when_it_exists_under_cwd() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README"), "hi").unwrap();
    assert!(local_path("README", Some(dir.path())).is_some());
    assert_eq!(local_path("CHANGELOG", Some(dir.path())), None);
    assert_eq!(local_path("README", None), None);
}

/// The Codex `view_image` shape: a bare absolute path, no scheme. The
/// platform opener refuses it, so it must classify as a local image.
#[test]
fn a_bare_absolute_image_path_is_a_local_image() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.PNG");
    std::fs::write(&path, b"not really a png").unwrap();

    assert_eq!(
        classify(path.to_str().unwrap(), None),
        LinkTarget::Local {
            path,
            line: None,
            kind: LocalKind::Image,
        }
    );
}

#[test]
fn kinds_follow_the_probe_then_the_extension() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("notes.txt");
    let unknown = dir.path().join("blob.xyz");
    let pdf = dir.path().join("paper.pdf");
    let sub = dir.path().join("out");
    for f in [&text, &unknown, &pdf] {
        std::fs::write(f, "x").unwrap();
    }
    std::fs::create_dir(&sub).unwrap();

    let kind = |p: &Path| match classify(p.to_str().unwrap(), None) {
        LinkTarget::Local { kind, .. } => kind,
        other => panic!("expected a local target, got {other:?}"),
    };
    assert_eq!(kind(&text), LocalKind::Text);
    assert_eq!(kind(&unknown), LocalKind::Text);
    assert_eq!(kind(&pdf), LocalKind::Binary);
    assert_eq!(kind(&sub), LocalKind::Directory);
    assert_eq!(kind(&dir.path().join("gone.rs")), LocalKind::Missing);
}

/// A remote session's paths are never probed here — not even `file://`,
/// which would otherwise open the local file of the same name.
#[test]
fn a_remote_session_keeps_urls_and_refuses_every_path() {
    assert_eq!(classify_remote("/tmp"), LinkTarget::Remote);
    assert_eq!(classify_remote("file:///tmp"), LinkTarget::Remote);
    // No local path form on any host, the way `file:///tmp` has none on
    // Windows — so this pins the rule on the platform the tests run on.
    assert_eq!(
        classify_remote("file://server/share/a.rs"),
        LinkTarget::Remote
    );
    assert_eq!(classify_remote("src/main.rs:12"), LinkTarget::Remote);
    assert_eq!(classify_remote("#heading"), LinkTarget::Opaque);
    assert_eq!(
        classify_remote("https://example.com"),
        LinkTarget::Web {
            url: "https://example.com".into()
        }
    );
}

/// A resource that is gone reports as missing rather than reading as a
/// word — the silent no-op the button started out with.
#[test]
fn a_relative_resource_resolves_against_cwd_even_when_absent() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        classify_resource("shot.png", None, Some(dir.path())),
        LinkTarget::Local {
            path: dir.path().join("shot.png"),
            line: None,
            kind: LocalKind::Missing,
        }
    );
    std::fs::write(dir.path().join("shot.png"), b"x").unwrap();
    assert!(matches!(
        classify_resource("shot.png", None, Some(dir.path())),
        LinkTarget::Local {
            kind: LocalKind::Image,
            ..
        }
    ));
    assert_eq!(
        classify_resource("shot.png", None, None),
        LinkTarget::Opaque
    );
    assert_eq!(
        classify_resource("https://example.com/a.png", None, None),
        LinkTarget::Web {
            url: "https://example.com/a.png".into()
        }
    );
}

/// Image extensions recover from inaccurate tool MIME metadata; the opener
/// and preview must still agree.
#[test]
fn image_mime_or_extension_enables_resource_images() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("artifact"), b"x").unwrap();
    std::fs::write(dir.path().join("picture.png"), b"x").unwrap();
    let kind = |uri: &str, mime: Option<&str>| match classify_resource(uri, mime, Some(dir.path()))
    {
        LinkTarget::Local { path, kind, .. } => {
            // A missing file previews nothing, so only a real one can disagree.
            if kind != LocalKind::Missing {
                assert_eq!(is_image_resource(&path, mime), kind == LocalKind::Image);
            }
            kind
        }
        other => panic!("expected a local target, got {other:?}"),
    };
    assert_eq!(kind("artifact", None), LocalKind::Text);
    assert_eq!(kind("artifact", Some("image/png")), LocalKind::Image);
    assert_eq!(kind("picture.png", None), LocalKind::Image);
    assert_eq!(kind("picture.png", Some("text/plain")), LocalKind::Image);
    assert_eq!(
        kind("picture.png", Some("application/octet-stream")),
        LocalKind::Image
    );
    assert_eq!(kind("gone.png", Some("image/png")), LocalKind::Missing);
}

/// A share is refused before the disk is asked about it: on Windows the
/// probe itself would authenticate to the attacker's host.
#[cfg(windows)]
#[test]
fn a_network_share_is_never_probed() {
    for link in ["\\\\evil\\share\\a.png", "//evil/share/a.png"] {
        assert_eq!(resource_path(link, None), None, "{link}");
        assert_eq!(classify(link, None), LinkTarget::Opaque, "{link}");
        assert_eq!(
            classify_resource(link, None, None),
            LinkTarget::Opaque,
            "{link}"
        );
    }
}

#[test]
fn a_resource_path_is_resolved_without_the_disk() {
    let cwd = Path::new("/work");
    assert_eq!(resource_path("a.png", Some(cwd)), Some(cwd.join("a.png")));
    assert_eq!(resource_path("a.png", None), None);
    assert_eq!(resource_path("mcp://server/a.png", Some(cwd)), None);
    assert_eq!(resource_path("https://example.com/a.png", Some(cwd)), None);
    assert_eq!(resource_path("file://server/share/a.png", Some(cwd)), None);
}

#[test]
fn urls_are_web_and_anchors_are_opaque() {
    assert_eq!(
        classify("https://example.com/a.rs:75", None),
        LinkTarget::Web {
            url: "https://example.com/a.rs:75".into()
        }
    );
    assert_eq!(
        classify("mailto:a@example.com", None),
        LinkTarget::Web {
            url: "mailto:a@example.com".into()
        }
    );
    assert_eq!(classify("#local-heading", None), LinkTarget::Opaque);
    assert_eq!(classify("just-a-word", None), LinkTarget::Opaque);
}
