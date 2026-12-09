//! Skills filesystem watcher — recursive notify subscriptions on
//! `<lane>/.claude/skills/` (project) and `~/.claude/skills/`
//! (personal).
//!
//! An FSEvent thread owns the `notify::Watcher`; a debounce thread
//! collapses event bursts (atomic-rename saves emit ≥3 events) into one
//! [`SkillsEvent`] per scope per [`DEBOUNCE`] window. Dropping
//! [`SkillsWatcherHandle`] drops the watcher, which disconnects the raw
//! channel and lets the debounce thread exit.
//!
//! Two macOS quirks:
//! - FSEvents reports canonicalised paths (`/var → /private/var`), so
//!   the closure compares against `canonicalize(...)` of each root.
//! - When the target skills dir doesn't exist yet, subscribing to it
//!   would fail, so we watch the closest existing ancestor and filter
//!   events via `starts_with`. Creating the first skill externally then
//!   still fires a `Reloaded` without restarting the watcher.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use super::watch_target::WatchTarget;
use crate::agent::skills::SkillScope;

/// Coalescing window. Atomic-rename saves emit a burst (delete +
/// create + modify within ~ms); 100 ms is long enough to cover the
/// burst, short enough that the panel feels live.
const DEBOUNCE: Duration = Duration::from_millis(100);

/// One coalesced reload signal per scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillsEvent {
    Reloaded(SkillScope),
}

/// Caller-side handle. Dropping it drops the [`crate::watchers::dir::DirWatcher`]
/// (stops the watch), which disconnects the raw channel and ends the debounce
/// thread. Re-spawned on lane changes — dropping the old handle releases the
/// old watcher, so re-anchoring never leaks.
pub struct SkillsWatcherHandle {
    pub(super) _watcher: crate::watchers::dir::DirWatcher,
}

/// Spawn the watcher. `project_dir` is `None` when no lane is
/// active (an empty workspace) — the watcher then only subscribes to the
/// personal scope.
///
/// Returns `(events, handle)`: the pump task takes ownership of
/// `events`, while the handle stays on `Workspace` so dropping it
/// stops the worker threads.
pub fn spawn(
    project_dir: Option<PathBuf>,
    personal_dir: PathBuf,
    plugin_cache_dir: PathBuf,
) -> (mpsc::Receiver<SkillsEvent>, SkillsWatcherHandle) {
    use notify::RecursiveMode;

    let (event_tx, event_rx) = mpsc::channel::<SkillsEvent>();

    // Resolve canonical forms so the `starts_with` checks line up with what
    // FSEvents reports. When the target doesn't exist yet, we still derive a
    // canonical match path from whatever ancestor *does* exist — otherwise the
    // raw target path won't match the canonicalised event paths macOS reports
    // through its `/var → /private/var` redirect. See
    // `WatchTarget` for the derivation — it also keeps the given spelling,
    // which is what inotify and ReadDirectoryChangesW report.
    let project_anchor = project_dir
        .as_deref()
        .and_then(|p| nearest_existing_ancestor(p, 2));
    let personal_anchor = nearest_existing_ancestor(&personal_dir, 1);
    // Plugin cache lives under `~/.claude/plugins/cache/`. If the
    // user has never installed a marketplace plugin, this whole tree
    // is missing, so allow ascending to `~/.claude` — same depth as
    // personal.
    let plugin_anchor = nearest_existing_ancestor(&plugin_cache_dir, 2);

    let project_match = project_dir
        .as_deref()
        .map(|p| WatchTarget::new(p, project_anchor.as_deref()));
    let personal_match = WatchTarget::new(&personal_dir, personal_anchor.as_deref());
    let plugin_match = WatchTarget::new(&plugin_cache_dir, plugin_anchor.as_deref());

    // Subscribe to the closest existing ancestor when the target skill
    // directory itself doesn't exist yet; the `classify` `starts_with` filter
    // ignores events outside the target subtree. Plugin and personal anchors
    // often coincide (`~/.claude`) — de-dup to avoid double FSEvents
    // bookkeeping.
    let mut anchors: Vec<PathBuf> = Vec::new();
    if let Some(a) = &project_anchor {
        anchors.push(a.clone());
    }
    if let Some(a) = &personal_anchor {
        anchors.push(a.clone());
    }
    if let Some(a) = &plugin_anchor {
        let already_covered = personal_anchor
            .as_deref()
            .is_some_and(|p| a.starts_with(p) || p.starts_with(a));
        if !already_covered {
            anchors.push(a.clone());
        }
    }

    let has_project = project_match.is_some();
    let classify = move |event: &notify::Event| {
        let mut out = Vec::new();
        for path in &event.paths {
            let scope = if let Some(proj) = &project_match
                && proj.contains(path)
            {
                SkillScope::Project
            } else if plugin_match.contains(path) {
                // Plugin cache lives under `~/.claude`, so its prefix overlaps
                // with personal_match. Test it first so plugin events don't get
                // mis-routed to the personal scope.
                SkillScope::Plugin
            } else if personal_match.contains(path) {
                SkillScope::Personal
            } else {
                continue;
            };
            out.push(scope);
        }
        out
    };
    // An FSEvents drop (sleep/wake) can't say which scope changed, so reload
    // every scope `classify` can route. This MUST stay in lockstep with
    // classify: a missing scope here silently breaks recovery for it.
    // Plugin and Personal are listed unconditionally on purpose — their dirs
    // overlap (plugin cache lives under `~/.claude`), so gating on a single
    // anchor could under-emit a scope still reachable via the other's watch.
    // Over-emitting an absent scope is a harmless no-op reload; under-emitting
    // is the dangerous case. Project is the only scope truly absent with no
    // active lane.
    let rescan = move || {
        let mut out = vec![SkillScope::Plugin, SkillScope::Personal];
        if has_project {
            out.push(SkillScope::Project);
        }
        out
    };

    let (raw_rx, watcher) = crate::watchers::dir::spawn_dir_watcher(
        &anchors,
        RecursiveMode::Recursive,
        classify,
        rescan,
    );

    // Debounce thread: drain raw events per DEBOUNCE window, emit one
    // event per scope that fired during the window. Exits when the
    // raw channel disconnects (FSEvent thread shut down).
    std::thread::spawn(move || {
        while let Ok(first_scope) = raw_rx.recv() {
            let mut pending = ScopeFlags::default();
            pending.set(first_scope);

            let deadline = std::time::Instant::now() + DEBOUNCE;
            loop {
                let now = std::time::Instant::now();
                if now >= deadline {
                    break;
                }
                match raw_rx.recv_timeout(deadline - now) {
                    Ok(scope) => pending.set(scope),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => {
                        flush(&pending, &event_tx);
                        return;
                    }
                }
            }
            if !flush(&pending, &event_tx) {
                break;
            }
        }
    });

    (event_rx, SkillsWatcherHandle { _watcher: watcher })
}

/// Per-scope pending bits used by the debounce thread. Adding a
/// scope is idempotent; the entire bitset is flushed at the end of
/// each window. Centralising this means new scopes (e.g. Plugin) don't
/// touch the burst-collapse logic at all.
#[derive(Clone, Copy, Default)]
struct ScopeFlags {
    project: bool,
    personal: bool,
    plugin: bool,
}

impl ScopeFlags {
    fn set(&mut self, scope: SkillScope) {
        match scope {
            SkillScope::Project => self.project = true,
            SkillScope::Personal => self.personal = true,
            SkillScope::Plugin => self.plugin = true,
        }
    }
}

/// Send one `Reloaded(scope)` per pending bit. Returns `false` when
/// the receiver has dropped, so the debounce thread can exit.
fn flush(pending: &ScopeFlags, tx: &mpsc::Sender<SkillsEvent>) -> bool {
    if pending.project && tx.send(SkillsEvent::Reloaded(SkillScope::Project)).is_err() {
        return false;
    }
    if pending.personal
        && tx
            .send(SkillsEvent::Reloaded(SkillScope::Personal))
            .is_err()
    {
        return false;
    }
    if pending.plugin && tx.send(SkillsEvent::Reloaded(SkillScope::Plugin)).is_err() {
        return false;
    }
    true
}

/// Walk up at most `max_ascend` levels from `target` until we find a
/// directory that exists, and return that. `None` when even the root
/// of `target`'s tree doesn't exist.
fn nearest_existing_ancestor(target: &Path, max_ascend: usize) -> Option<PathBuf> {
    let mut current = target.to_path_buf();
    let mut hops = 0usize;
    loop {
        if current.exists() {
            return Some(current);
        }
        if hops >= max_ascend {
            return None;
        }
        match current.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                current = parent.to_path_buf();
                hops += 1;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests;
