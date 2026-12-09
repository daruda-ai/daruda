//! Where a lane keeps its flows and its runs.
//!
//! `daruda_flow` documents this layout but does not own it — the engine
//! takes `run_dir` from whoever calls it, so the names live on the host
//! side. They live *here* rather than at each call site so there is one
//! place to change, and one entry on
//! `scripts/lint-daruda-path-literals.sh`'s whitelist.
//!
//! These are per-repository artifacts, deliberately **not** profile-scoped:
//! a flow is committed alongside the code it drives, and every profile
//! opening the same repo should see the same flows. That is the same
//! reasoning the Task editor's `.daruda/task-*.md` files are whitelisted
//! under.
//!
//! [`FlowOrigin`] is defined here, and so are the words that name one: the
//! panel row and the delete dialog both have to say which of the three
//! directories a file came from, and neither of those two callers can own the
//! wording without the other importing it sideways.

use std::path::{Path, PathBuf};

use crate::surface::strings as s;

use crate::runs::REPO_DIR;
/// Flow definitions the user authors and commits.
const FLOWS_DIR: &str = "flows";
/// The leaf every run lock hangs under. Named here because a test builds
/// its own root from it (`Workspace::lock_root`) and the shared production
/// root ends in the same word.
pub(in crate::workspace) const LOCKS_DIR: &str = "flow-locks";

/// Extensions a flow file may carry. Both are accepted because a file
/// named `.yml` that simply never appears in the picker is a worse
/// failure than one extra `ends_with`.
pub(in crate::workspace) const FLOW_EXTENSIONS: [&str; 2] = ["yaml", "yml"];
/// What a new flow is named with. `.yml` is still *listed* (above), but only
/// one spelling gets written, so a directory does not end up holding both.
const FLOW_EXT_DOT: &str = ".yaml";

pub(in crate::workspace) fn flows_dir(lane_cwd: &Path) -> PathBuf {
    lane_cwd.join(REPO_DIR).join(FLOWS_DIR)
}

/// The storage name, also used by external commands and legacy files.
///
/// Paths without a filename retain the full path as a nonempty fallback.
pub(in crate::workspace) fn flow_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Whether `path` is the flow `name` names: its file name, or its stem — how
/// a control caller or a task may name it.
pub(in crate::workspace) fn names_flow(path: &Path, name: &str) -> bool {
    let file = path.file_name().map(|n| n.to_string_lossy());
    let stem = path.file_stem().map(|n| n.to_string_lossy());
    file.as_deref() == Some(name) || stem.as_deref() == Some(name)
}

/// Read once while discovering or opening a file, never while rendering a row.
pub(in crate::workspace) fn read_flow_name(path: &Path) -> String {
    display_name(path, std::fs::read_to_string(path).ok().as_deref())
}

pub(in crate::workspace) fn display_name(path: &Path, text: Option<&str>) -> String {
    text.and_then(|text| daruda_flow::parse::parse_flow_file(text).ok())
        .and_then(|file| file.name)
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| flow_label(path))
}

/// Flows that belong to the person rather than to a repository, usable
/// from any lane.
///
/// Profile-scoped, unlike the per-repository directory above: this is the
/// user's own data, the same kind `config.toml` is, and a debug build must
/// not read and write a release install's copy.
///
/// Derived from the data directory the window was **given** rather than
/// from a fresh `default_data_dir()`: production passes exactly that, and
/// a test passes a temp one — resolving it again here would read the
/// developer's own flows in a suite that thought it was isolated.
pub(in crate::workspace) fn global_flows_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(FLOWS_DIR)
}

/// `<data_dir>/projects/<basename>-<hash>/flows/` — this project's flows in
/// the app's home rather than in its working tree.
///
/// The directory name comes from `daruda_config`'s project keying, the same
/// one holding that project's `config.toml`. Deriving a second key here would
/// be a second answer to "which directory is this repository's", and the
/// cross-profile isolation rule in the root `AGENTS.md` exists because that
/// question was answered four different ways once already.
pub(in crate::workspace) fn project_flows_dir(data_dir: &Path, repo_root: &Path) -> PathBuf {
    daruda_config::project::project_config_dir_in(data_dir, repo_root).join(FLOWS_DIR)
}

/// Where a flow file was found. The picker shows it, because the three
/// places can hold the same name and running the other one is silent.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum FlowOrigin {
    /// Committed with the repository, so everyone opening it has it.
    Repo,
    /// Under the app's own home, keyed by repository — this machine's flows
    /// for this project, shared by all of its lanes and committed nowhere.
    /// Where [`Workspace::create_flow`] writes.
    Project,
    /// This person's own, reachable from every lane of every project.
    Global,
}

/// What the origin word for a flow is, on a row and in a dialog about it.
pub(in crate::workspace) fn origin_label(origin: FlowOrigin) -> String {
    match origin {
        FlowOrigin::Repo => s::flow::panel_flow_origin_repo(),
        FlowOrigin::Project => s::flow::panel_flow_origin_project(),
        FlowOrigin::Global => s::flow::panel_flow_origin_global(),
    }
}

/// What the delete dialog says about a flow.
///
/// It names the origin because three directories can hold the same file name —
/// the row says which one it is, and a dialog that dropped that would ask about
/// `deploy.yaml` when two of them exist.
///
/// The repository's gets its own sentence, and not the one a warning would use:
/// a committed file is the *recoverable* case, and what the person actually
/// needs told is that the deletion lands in the working tree for everyone.
pub(in crate::workspace) fn delete_confirm_body(name: &str, origin: FlowOrigin) -> String {
    match origin {
        FlowOrigin::Repo => s::flow::delete_confirm_body_repo(name),
        other => s::flow::delete_confirm_body(name, origin_label(other)),
    }
}

/// A flow file and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct FoundFlow {
    pub path: PathBuf,
    pub origin: FlowOrigin,
    pub name: String,
}

pub(in crate::workspace) use crate::runs::runs_dir;

/// Where one lane's lock lives under `lock_root`. `None` when the lane's
/// path cannot be resolved — two spellings of one tree must not become two
/// locks, so an unresolvable tree has no answer rather than a guessed one.
///
/// `lock_root` comes from the window ([`Workspace::lock_root`]) rather than
/// being resolved here, for the reason [`global_flows_dir`] takes its
/// directory as an argument: a test passes its own and must not reach the
/// developer's.
///
/// One derivation shared with the engine ([`daruda_flow::lock::lock_dir_for`]):
/// the engine takes the lock and the app reads it, and a second answer to
/// "where is this tree's lock" would drift into the app reporting every live
/// run as idle.
pub(in crate::workspace) fn lane_lock_dir(lock_root: &Path, lane_cwd: &Path) -> Option<PathBuf> {
    let tree = daruda_flow::lock::CanonicalTree::resolve(lane_cwd).ok()?;
    Some(daruda_flow::lock::lock_dir_for(lock_root, &tree))
}

/// Drop a removed lane's lock directory. A lane is a worktree the user
/// creates and deletes, so the engine's "bounded by how many trees the
/// user has" leftovers are really bounded by how many they have ever had —
/// and they outlive the session, on disk, shared across profiles.
///
/// `dir` is resolved by the caller *before* the checkout goes: the lock is
/// keyed to the resolved tree, and a path already deleted resolves to
/// nothing. Dropping it for a removal that then fails costs nothing —
/// removal refuses a held lock, and the next run makes the directory
/// again.
pub(in crate::workspace) fn forget_lane_lock(dir: Option<PathBuf>) {
    let Some(dir) = dir else {
        return;
    };
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => daruda_store::observability::log_writer::LogWriter::log(
            daruda_store::observability::error_report::ErrorReport::new(
                crate::surface::strings::error::lane_flow_lock_cleanup_failed(),
            )
            .severity(daruda_store::observability::error_report::ErrorSeverity::Warning)
            .from_error(&e)
            .at(file!(), line!())
            .dedup("lane.lock.cleanup")
            .build(),
        ),
    }
}

/// Where this lane's runnable flows come from.
///
/// Named because the three paths are not interchangeable: `lane` is a lane
/// root and the other two are already-resolved flow directories, so a
/// consumer holding a bare tuple had to remember which one still needed
/// [`flows_dir`] applied. `project` is optional rather than empty — a lane
/// with no project has no project directory, and a placeholder path would be
/// read and watched as though it were a real one.
#[derive(Clone, Debug)]
pub(in crate::workspace) struct FlowSources {
    pub lane: PathBuf,
    pub project: Option<PathBuf>,
    pub global: PathBuf,
}

impl FlowSources {
    /// Every directory to read or watch, narrowest scope first, with the
    /// origin a file found there carries.
    ///
    /// The one place [`flows_dir`] is applied to the lane root, so listing
    /// and watching cannot end up anchored on different directories. The
    /// origin travels along because listing needs it; the watcher drops it.
    pub(in crate::workspace) fn dirs(&self) -> Vec<(PathBuf, FlowOrigin)> {
        let mut dirs = vec![(flows_dir(&self.lane), FlowOrigin::Repo)];
        dirs.extend(
            self.project
                .iter()
                .map(|dir| (dir.clone(), FlowOrigin::Project)),
        );
        dirs.push((self.global.clone(), FlowOrigin::Global));
        dirs
    }

    /// Every flow this lane can run, by name, sorted — the repository's and
    /// the person's own together.
    ///
    /// A union rather than a fallback: "use the global ones only when the repo
    /// has none" means authoring a single repo flow makes every global one
    /// vanish from the picker, which is a cliff nobody asked for. The repo
    /// still has the last word where it has an opinion — see [`merge_flows`].
    /// The global directory is a field rather than resolved here: a caller
    /// fills it in (see `Workspace::flow_sources`), so what the picker offers
    /// is decided by state a test can set and not by whatever the machine
    /// happens to have.
    pub(in crate::workspace) fn list_flows(&self) -> Vec<FoundFlow> {
        merge_flows(self.groups())
    }

    /// The file `name` names: the first [`Self::list_flows`] entry
    /// [`names_flow`] accepts, so a run, a task and the pickers agree on it.
    /// Reads no file's contents, which the listing does for every display
    /// name.
    pub(in crate::workspace) fn locate(&self, name: &str) -> Option<(PathBuf, FlowOrigin)> {
        claim_flows(self.groups())
            .into_iter()
            .find(|(path, _)| names_flow(path, name))
    }

    fn groups(&self) -> Vec<(Vec<PathBuf>, FlowOrigin)> {
        self.dirs()
            .into_iter()
            .map(|(dir, origin)| (flow_files_in(&dir), origin))
            .collect()
    }
}

/// Narrowest scope wins a name, which is the order `groups` arrives in.
/// Sorted by file name so the list reads alphabetically whatever each entry's
/// origin is — sorting by path would clump them by directory, which is an
/// ordering nobody is looking for.
///
/// The precedence is the same reasoning as the config layers (project section
/// replaces user section): the closer a flow is to the repository, the more
/// specifically it was meant for it.
fn merge_flows(groups: Vec<(Vec<PathBuf>, FlowOrigin)>) -> Vec<FoundFlow> {
    claim_flows(groups)
        .into_iter()
        .map(|(path, origin)| FoundFlow {
            name: read_flow_name(&path),
            path,
            origin,
        })
        .collect()
}

/// [`merge_flows`]' choice of files, before any is read: the narrowest scope
/// claims each file name, and the result is sorted by file name.
fn claim_flows(groups: Vec<(Vec<PathBuf>, FlowOrigin)>) -> Vec<(PathBuf, FlowOrigin)> {
    let mut found: Vec<(PathBuf, FlowOrigin)> = Vec::new();
    let mut claimed: Vec<std::ffi::OsString> = Vec::new();
    for (paths, origin) in groups {
        for path in paths {
            let Some(name) = path.file_name().map(|n| n.to_os_string()) else {
                continue;
            };
            if claimed.contains(&name) {
                continue;
            }
            claimed.push(name);
            found.push((path, origin));
        }
    }
    found.sort_by(|a, b| a.0.file_name().cmp(&b.0.file_name()));
    found
}

/// Why a name typed into the new-flow field cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::workspace) enum FlowNameError {
    Empty,
    /// A separator would write outside the flows directory.
    HasSeparator,
    /// A character or device name Windows will not take — the file travels
    /// with the checkout, so the host writing it is not the only one.
    Unportable,
    /// Something already answers to this name in the directory being written.
    Taken,
}

/// Turn what a person typed into a file name, or say why it cannot be one.
///
/// The `.yaml` suffix is added rather than demanded: the extension is how the
/// listing recognises a flow, not something worth making someone type. A name
/// that already ends in it is left alone.
pub(in crate::workspace) fn flow_file_name(input: &str) -> Result<String, FlowNameError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(FlowNameError::Empty);
    }
    // Case-insensitively, and `.yml` too: whatever the listing takes as a
    // flow is not one to add `.yaml` to.
    let stem_len = |name: &str| {
        let lower = name.to_ascii_lowercase();
        FLOW_EXTENSIONS.iter().find_map(|ext| {
            let rest = lower.strip_suffix(ext)?.strip_suffix('.')?;
            Some(rest.len())
        })
    };
    let named = match stem_len(trimmed) {
        Some(_) => trimmed.to_string(),
        None => format!("{trimmed}{FLOW_EXT_DOT}"),
    };
    // A name that is only an extension is the empty case wearing a suffix.
    if stem_len(&named) == Some(0) {
        return Err(FlowNameError::Empty);
    }
    match crate::file_name::problem(&named) {
        Some(crate::file_name::NameProblem::Separator) => Err(FlowNameError::HasSeparator),
        Some(crate::file_name::NameProblem::Unportable) => Err(FlowNameError::Unportable),
        None => Ok(named),
    }
}

/// The same, refused when `dir` already holds that name. Kept separate from
/// [`flow_file_name`] so the syntax rules stay testable without a filesystem.
pub(in crate::workspace) fn flow_file_name_in(
    dir: &Path,
    input: &str,
) -> Result<PathBuf, FlowNameError> {
    let named = flow_file_name(input)?;
    let path = dir.join(&named);
    if path.exists() {
        return Err(FlowNameError::Taken);
    }
    Ok(path)
}

/// A missing directory is an empty list rather than an error — a lane that
/// has never authored a flow is the common case, not a failure.
fn flow_files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && has_flow_extension(p))
        .collect()
}

/// Case-insensitively: `ship.YAML` is a flow file, not one to add `.yaml` to.
fn has_flow_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        FLOW_EXTENSIONS
            .iter()
            .any(|flow| e.eq_ignore_ascii_case(flow))
    })
}

#[cfg(test)]
mod tests;
