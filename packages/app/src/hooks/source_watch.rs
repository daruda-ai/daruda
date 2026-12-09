//! Watch source trees without recursively subscribing to their parent homes.

use std::{collections::BTreeSet, path::PathBuf, sync::mpsc::Receiver};

use super::watch_target::WatchTarget;

pub(crate) struct SourceWatch {
    subscriptions: Vec<(Receiver<()>, crate::watchers::dir::DirWatcher)>,
}

impl SourceWatch {
    pub(crate) fn new(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut recursive = BTreeSet::new();
        let mut parents = BTreeSet::new();
        let mut targets = Vec::new();
        let mut pending: Vec<_> = paths.into_iter().map(|path| (path, 0)).collect();
        let mut seen = BTreeSet::new();
        while let Some((path, depth)) = pending.pop() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let anchor = path.ancestors().find(|p| p.exists());
            targets.push(WatchTarget::new(&path, anchor));
            if path.is_dir() {
                recursive.insert(daruda_core::path::canonicalize_or_self(&path));
            }
            // Keep lexical parents for replacement and physical parents for
            // edits through a file symlink's external destination.
            for spelling in [path.clone(), daruda_core::path::canonicalize_or_self(&path)] {
                if let Some(parent) = spelling
                    .parent()
                    .and_then(|p| p.ancestors().find(|a| a.is_dir()))
                {
                    parents.insert(daruda_core::path::canonicalize_or_self(parent));
                }
            }
            for ancestor in path.ancestors() {
                if std::fs::symlink_metadata(ancestor).is_ok_and(|m| m.is_symlink())
                    && let Some(parent) = ancestor.parent()
                {
                    parents.insert(daruda_core::path::canonicalize_or_self(parent));
                    // A dangling link still has a destination whose nearest
                    // existing parent must detect the first file creation.
                    if depth < 40
                        && let Ok(destination) = std::fs::read_link(ancestor)
                    {
                        let destination = if destination.is_absolute() {
                            destination
                        } else {
                            parent.join(destination)
                        };
                        if let Ok(tail) = path.strip_prefix(ancestor) {
                            pending.push((destination.join(tail), depth + 1));
                        }
                    }
                }
            }
        }
        let subscriptions = [
            (recursive, notify::RecursiveMode::Recursive),
            (parents, notify::RecursiveMode::NonRecursive),
        ]
        .into_iter()
        .filter(|(anchors, _)| !anchors.is_empty())
        .map(|(anchors, mode)| {
            let targets = targets.clone();
            crate::watchers::dir::spawn_dir_watcher(
                &anchors.into_iter().collect::<Vec<_>>(),
                mode,
                move |event| {
                    if invalidates(event, &targets) {
                        vec![()]
                    } else {
                        Vec::new()
                    }
                },
                || vec![()],
            )
        })
        .collect();
        Self { subscriptions }
    }

    pub(crate) fn changed(&self) -> bool {
        self.subscriptions
            .iter()
            .fold(false, |changed, (events, _)| {
                events.try_iter().count() > 0 || changed
            })
    }
}

fn invalidates(event: &notify::Event, targets: &[WatchTarget]) -> bool {
    !matches!(event.kind, notify::EventKind::Access(_))
        && event
            .paths
            .iter()
            .any(|p| targets.iter().any(|t| t.affected_by(p)))
}

#[cfg(test)]
mod tests;
