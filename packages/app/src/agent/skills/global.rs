//! GPUI Global wrapper for [`SkillsState`].
//!
//! `SkillsState` is GPUI-free, so the orphan rule blocks a bare
//! `impl Global` from here. The newtype carries the marker plus
//! `Deref`/`DerefMut` so callers use it without `.0` boilerplate.

use std::ops::{Deref, DerefMut};

use gpui::{App, BorrowAppContext, Global};

use super::SkillsState;

/// Newtype over `SkillsState` so the `impl Global` marker lives in the app
/// crate.
#[derive(Default)]
pub struct GlobalSkills(pub(crate) SkillsState);

impl Global for GlobalSkills {}

impl Deref for GlobalSkills {
    type Target = SkillsState;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for GlobalSkills {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Register state without filesystem work, including in workspace fixtures.
pub fn init(cx: &mut App) {
    crate::status_icon_themes::init(cx);
    if !cx.has_global::<GlobalSkills>() {
        cx.set_global(GlobalSkills::default());
    }
}

struct PluginCatalog {
    _task: gpui::Task<()>,
}
impl Global for PluginCatalog {}

/// The default Settings catalog is independent of pane-specific libraries.
/// Start once at app bootstrap; tests can register state without real watches.
pub(crate) fn start_catalog(cx: &mut App) {
    init(cx);
    if !cx.has_global::<PluginCatalog>() {
        let task = cx.spawn(async move |cx| {
            loop {
                let (watch, plugins, themes) = cx
                    .background_executor()
                    .spawn(async {
                        let root = super::plugins::plugins_root();
                        let personal = super::scan::skills_personal_dir();
                        snapshot(
                            &root,
                            &personal,
                            &daruda_store::persistence::status_icon_themes_dir(),
                        )
                    })
                    .await;
                cx.update(|cx| {
                    cx.update_global::<crate::status_icon_themes::StatusIconThemes, _>(
                        |state, _| {
                            state.0 = themes;
                        },
                    );
                    cx.update_global::<GlobalSkills, _>(|state, _| {
                        state.plugin = plugins;
                        state.last_scanned = Some(std::time::SystemTime::now());
                    });
                });
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(200))
                        .await;
                    if watch.changed() {
                        break;
                    }
                }
            }
        });
        cx.set_global(PluginCatalog { _task: task });
    }
}

fn snapshot(
    root: &std::path::Path,
    personal: &std::path::Path,
    themes_dir: &std::path::Path,
) -> (
    crate::hooks::source_watch::SourceWatch,
    Vec<super::Skill>,
    crate::status_icon_themes::Catalog,
) {
    let installs = super::plugins::read_installed_plugins(&root.join("installed_plugins.json"));
    let sources = crate::status_icon_themes::sources(themes_dir, &installs);
    let mut paths = vec![root.to_path_buf(), personal.to_path_buf()];
    paths.extend(installs.iter().map(|p| p.install_path.clone()));
    paths.extend(
        super::plugins::read_known_marketplaces(&root.join("known_marketplaces.json"))
            .into_iter()
            .map(|p| p.install_location),
    );
    paths.extend(sources.iter().map(|(_, path)| path.clone()));
    let watch = crate::hooks::source_watch::SourceWatch::new(paths);
    (
        watch,
        super::scan::scan_plugins_at(root, personal),
        crate::status_icon_themes::load(&sources),
    )
}

#[cfg(test)]
mod tests;
