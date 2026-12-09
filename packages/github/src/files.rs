//! A pull request's changed files, one page at a time, as `gh api
//! repos/{owner}/{name}/pulls/{number}/files?per_page=100&page=N` answers
//! them: what changed in each, by how many lines, and its patch when GitHub
//! sends one. Read page by page so a large pull request keeps what arrived.

use serde::Deserialize;

use crate::GhError;

/// GitHub lists at most this many files of one pull request.
pub const PR_FILES_MAX: usize = 3_000;
/// Files per page, GitHub's largest.
pub const PR_FILES_PER_PAGE: usize = 100;
/// The last page GitHub's cap leaves.
const LAST_PAGE: u32 = (PR_FILES_MAX / PR_FILES_PER_PAGE) as u32;

/// How a file changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChange {
    Added,
    Removed,
    Modified,
    /// Moved from `from`, possibly with edits.
    Renamed {
        from: String,
    },
    /// Copied from `from`.
    Copied {
        from: String,
    },
    /// Only its mode or similar changed.
    Changed,
    Unchanged,
}

/// One changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrFile {
    pub path: String,
    pub change: FileChange,
    pub additions: u32,
    pub deletions: u32,
    /// The unified diff's hunks. `None` when GitHub leaves it out: a binary
    /// file, or one too large for the API to diff. Empty when nothing in
    /// the text changed, as for a mode change.
    pub patch: Option<String>,
    /// GitHub's blob id of the file's content as listed: it changes exactly
    /// when the content does, which is what a mark of having viewed the file
    /// is checked against. `None` when GitHub leaves it out.
    pub blob: Option<String>,
}

/// Every file GitHub lists for a pull request: what a fake is scripted
/// with, and paged as GitHub pages it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrFiles {
    pub files: Vec<PrFile>,
}

/// One page of a pull request's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrFilesPage {
    pub files: Vec<PrFile>,
    /// The page to read next: this one was full. A full page can be the
    /// last, in which case the next is empty.
    pub next: Option<u32>,
    /// A full page at GitHub's cap: the pull request may change more files
    /// than GitHub lists.
    pub capped: bool,
}

impl PrFilesPage {
    /// What a page of `files`, page number `page`, leads to.
    pub fn of(files: Vec<PrFile>, page: u32) -> Self {
        let full = files.len() >= PR_FILES_PER_PAGE;
        Self {
            files,
            next: (full && page < LAST_PAGE).then_some(page + 1),
            capped: full && page >= LAST_PAGE,
        }
    }
}

/// What a file holds at one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileText {
    Text(String),
    /// Not UTF-8, or holding a NUL byte: nothing to diff by line.
    Binary,
    /// No such file at that commit, as for one added or removed.
    Absent,
}

impl FileText {
    /// Read a file's raw bytes.
    pub(crate) fn of(bytes: Vec<u8>) -> Self {
        if bytes.contains(&0) {
            return Self::Binary;
        }
        String::from_utf8(bytes).map_or(Self::Binary, Self::Text)
    }
}

/// `path` as a URL path, each segment percent-encoded: a file name may hold
/// spaces, `#`, `?` or any other byte.
pub(crate) fn url_path(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            segment
                .bytes()
                .map(|byte| match byte {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        char::from(byte).to_string()
                    }
                    _ => format!("%{byte:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The merge base `--jq .merge_base_commit.sha` prints from a comparison.
pub(crate) fn parse_merge_base(out: &str) -> Result<String, GhError> {
    let sha = out.trim();
    if sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(sha.to_owned())
    } else {
        Err(GhError::Parse(format!("compare: no merge base in {sha:?}")))
    }
}

#[derive(Deserialize)]
struct RawFile {
    filename: String,
    status: String,
    additions: u32,
    deletions: u32,
    #[serde(default)]
    patch: Option<String>,
    #[serde(default)]
    previous_filename: Option<String>,
    #[serde(default)]
    sha: Option<String>,
}

/// Parse page `page`: an array of files.
pub(crate) fn parse_pr_files_page(json: &str, page: u32) -> Result<PrFilesPage, GhError> {
    let raw: Vec<RawFile> =
        serde_json::from_str(json).map_err(|e| GhError::Parse(format!("pr files: {e}")))?;
    let files: Vec<PrFile> = raw
        .into_iter()
        .map(|raw| {
            let from = || raw.previous_filename.clone().unwrap_or_default();
            let change = match raw.status.as_str() {
                "added" => FileChange::Added,
                "removed" => FileChange::Removed,
                "modified" => FileChange::Modified,
                "renamed" => FileChange::Renamed { from: from() },
                "copied" => FileChange::Copied { from: from() },
                "unchanged" => FileChange::Unchanged,
                // "changed", and any status GitHub adds later.
                _ => FileChange::Changed,
            };
            PrFile {
                path: raw.filename,
                change,
                additions: raw.additions,
                deletions: raw.deletions,
                patch: raw.patch,
                blob: raw.sha,
            }
        })
        .collect();
    Ok(PrFilesPage::of(files, page))
}

#[cfg(test)]
mod tests;
