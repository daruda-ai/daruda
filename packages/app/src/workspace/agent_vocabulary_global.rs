//! App-wide owner of persisted ACP mode/model vocabularies.
//!
//! Every Workspace mirrors this Global, and pushes it into its open Settings. Keeping the
//! mutable cache here prevents one window from replacing another window's
//! newer `agent_vocabulary.json` snapshot.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use daruda_store::agent_vocabulary::{AgentVocabularyCache, VocabEntry};
use gpui::{App, BorrowAppContext as _, Global};

pub(crate) struct AgentVocabularyGlobal {
    caches: BTreeMap<PathBuf, AgentVocabularyCache>,
}

impl Global for AgentVocabularyGlobal {}

/// Install `data_dir`'s cache if this process has not seen that store yet.
/// Production has one profile directory; path-keying also keeps test stores
/// isolated when one app context constructs multiple workspaces.
pub(crate) fn install_path(cx: &mut App, data_dir: &Path) {
    let data_dir = data_dir.to_path_buf();
    if !cx.has_global::<AgentVocabularyGlobal>() {
        cx.set_global(AgentVocabularyGlobal {
            caches: BTreeMap::from([(data_dir.clone(), AgentVocabularyCache::load_in(&data_dir))]),
        });
        return;
    }
    if !cx
        .global::<AgentVocabularyGlobal>()
        .caches
        .contains_key(&data_dir)
    {
        let loaded = AgentVocabularyCache::load_in(&data_dir);
        cx.update_global::<AgentVocabularyGlobal, _>(|global, _| {
            global.caches.insert(data_dir, loaded);
        });
    }
}

pub(crate) fn snapshot(cx: &App, data_dir: &Path) -> AgentVocabularyCache {
    cx.global::<AgentVocabularyGlobal>()
        .caches
        .get(data_dir)
        .cloned()
        .unwrap_or_default()
}

/// Apply one agent advertisement to the shared cache and persist the exact
/// shared snapshot. `None` means the event carried no replacement for that
/// axis; `Some([])` is a known-empty advertisement and is recorded.
pub(crate) fn record(
    cx: &mut App,
    data_dir: &Path,
    agent_id: &str,
    source: &str,
    modes: Option<Vec<VocabEntry>>,
    models: Option<Vec<VocabEntry>>,
) -> std::io::Result<bool> {
    install_path(cx, data_dir);
    let data_dir = data_dir.to_path_buf();
    let mut next = snapshot(cx, &data_dir);
    let mut changed = false;
    if let Some(modes) = modes {
        changed |= next.record_modes(agent_id, source, modes);
    }
    if let Some(models) = models {
        changed |= next.record_models(agent_id, source, models);
    }
    if !changed {
        return Ok(false);
    }

    next.save_in(&data_dir)?;
    cx.update_global::<AgentVocabularyGlobal, _>(|global, _| {
        global.caches.insert(data_dir, next);
    });
    Ok(true)
}

#[cfg(test)]
mod tests;
