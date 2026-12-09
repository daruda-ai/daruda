//! `pr_files_14116.json` (a rename and an edit) and `pr_files_15003.json`
//! (one added file whose name holds a space) are the one page of
//! `gh api --paginate --slurp repos/cli/cli/pulls/<n>/files?per_page=100`
//! with gh 2.74.2, 2026-11-17: `--slurp`'s outer array removed, which
//! leaves exactly what the single page answers.

use super::*;

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn recorded_pages_read_as_changes_with_their_patches() {
    let renamed = parse_pr_files_page(&fixture("pr_files_14116.json"), 1).unwrap();
    assert_eq!(
        (renamed.next, renamed.capped),
        (None, false),
        "a short page is the last"
    );
    assert_eq!(renamed.files.len(), 2);
    assert_eq!(renamed.files[0].path, ".github/skills/code-review/SKILL.md");
    assert_eq!(
        renamed.files[0].change,
        FileChange::Renamed {
            from: ".github/skills/cli-code-reviewer/SKILL.md".into()
        }
    );
    assert_eq!(renamed.files[1].change, FileChange::Modified);
    assert!(renamed.files.iter().all(|file| file.patch.is_some()));
    assert_eq!(
        renamed.files[0].blob.as_deref(),
        Some("af523ae55eee50554bf6454251bf0ce82ecca903"),
        "the content's blob id, which viewed marks are checked against"
    );

    let added = parse_pr_files_page(&fixture("pr_files_15003.json"), 1).unwrap();
    assert_eq!(added.files[0].path, "READ ME");
    assert_eq!(added.files[0].change, FileChange::Added);
    assert_eq!(
        (added.files[0].additions, added.files[0].deletions),
        (122, 0)
    );
    assert!(added.files[0].patch.as_deref().unwrap().starts_with("@@"));
}

#[test]
fn a_file_without_a_patch_and_unknown_statuses_are_kept() {
    let mut page: serde_json::Value =
        serde_json::from_str(&fixture("pr_files_14116.json")).unwrap();
    let file = &mut page[1];
    file.as_object_mut().unwrap().remove("patch");
    file["status"] = "removed".into();
    page[0]["status"] = "something-new".into();
    let files = parse_pr_files_page(&page.to_string(), 1).unwrap().files;
    assert_eq!(files[1].change, FileChange::Removed);
    assert_eq!(files[1].patch, None, "binary or too large: no diff");
    assert_eq!(files[0].change, FileChange::Changed);
    page[0]["patch"] = "".into();
    let files = parse_pr_files_page(&page.to_string(), 1).unwrap().files;
    assert_eq!(
        files[0].patch.as_deref(),
        Some(""),
        "an empty patch is no line change, not a missing diff"
    );
    assert!(matches!(
        parse_pr_files_page("{}", 1),
        Err(GhError::Parse(_))
    ));
}

#[test]
fn file_bytes_read_as_text_unless_binary() {
    // (label, bytes, expected)
    let cases = [
        (
            "text",
            b"fn main() {}\n".to_vec(),
            FileText::Text("fn main() {}\n".into()),
        ),
        ("a NUL byte", b"PNG\0data".to_vec(), FileText::Binary),
        ("not UTF-8", vec![0xff, 0xfe, b'a'], FileText::Binary),
        ("empty", Vec::new(), FileText::Text(String::new())),
    ];
    for (label, bytes, expected) in cases {
        assert_eq!(FileText::of(bytes), expected, "{label}");
    }
}

#[test]
fn a_path_is_sent_with_each_segment_encoded() {
    assert_eq!(url_path("src/a b/c#1?.rs"), "src/a%20b/c%231%3F.rs");
    assert_eq!(url_path("READ ME"), "READ%20ME");
    assert_eq!(url_path("dir/한.txt"), "dir/%ED%95%9C.txt");
}

#[test]
fn the_merge_base_is_read_from_a_comparison() {
    // What `--jq .merge_base_commit.sha` printed for cli/cli#14116,
    // 2026-11-18.
    assert_eq!(
        parse_merge_base("144728803d9cd4c540d33a26ece728db65e2b357\n").unwrap(),
        "144728803d9cd4c540d33a26ece728db65e2b357"
    );
    for out in ["", "null\n", "{}"] {
        assert!(
            matches!(parse_merge_base(out), Err(GhError::Parse(_))),
            "{out:?}"
        );
    }
}

#[test]
fn a_full_page_leads_to_the_next_until_the_cap() {
    let file = |n: usize| PrFile {
        path: format!("f{n}"),
        change: FileChange::Modified,
        additions: 1,
        deletions: 0,
        patch: None,
        blob: None,
    };
    let full = || (0..PR_FILES_PER_PAGE).map(file).collect::<Vec<_>>();
    // (label, files, page, next, capped)
    let cases = [
        ("a short page ends it", vec![file(0)], 1, None, false),
        ("an empty page ends it", Vec::new(), 2, None, false),
        ("a full page leads on", full(), 1, Some(2), false),
        (
            "a full page before the cap leads on",
            full(),
            29,
            Some(30),
            false,
        ),
        ("a full last page is capped", full(), 30, None, true),
    ];
    for (label, files, page, next, capped) in cases {
        let page = PrFilesPage::of(files, page);
        assert_eq!((page.next, page.capped), (next, capped), "{label}");
    }
}
