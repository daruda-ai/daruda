//! GPUI `Global` carrying the user config layer.
//!
//! Mirrors zed's settings-store shape: consumers subscribe via
//! `cx.observe_global::<SettingsStore>` and mutations go through
//! `cx.update_global` so observers fire on return. Each window resolves its
//! own project layer on top (`Workspace::apply_store_config`).

use daruda_config::{Config, SettingsPatch};
use gpui::{App, Global};
#[cfg(any(test, feature = "test-support"))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

/// Parsed user config and the writer that persists it.
pub struct SettingsStore {
    user: Arc<Config>,
    writer: ConfigWriter,
}

/// Ordered persistence boundary for user settings. GPUI's mutable global
/// update serializes access to this writer.
struct ConfigWriter {
    path: PathBuf,
    #[cfg(any(test, feature = "test-support"))]
    _temp_dir: Option<tempfile::TempDir>,
}

impl Default for ConfigWriter {
    fn default() -> Self {
        // In a test process, never the developer's own `config.toml`. A
        // fixture that read it would inherit whichever switches that person
        // happens to have on, such as a remote channel, and one that patched
        // it would rewrite their settings.
        // [`SettingsStore::set_user_for_testing`] replaces
        // this with a directory it seeds itself.
        #[cfg(any(test, feature = "test-support"))]
        if daruda_core::isolation::isolated() {
            let temp_dir = tempfile::tempdir().expect("settings test temp dir");
            return Self {
                path: temp_dir.path().join("config.toml"),
                _temp_dir: Some(temp_dir),
            };
        }
        Self {
            path: daruda_config::config_path(),
            #[cfg(any(test, feature = "test-support"))]
            _temp_dir: None,
        }
    }
}

impl ConfigWriter {
    fn write(&self, patch: &SettingsPatch) -> Result<Config, daruda_config::ConfigFileError> {
        daruda_config::apply_settings_patch_to(patch, &self.path)
    }

    fn write_if_unchanged(
        &self,
        patch: &SettingsPatch,
        expected: &Config,
    ) -> Result<Config, daruda_config::SettingsPatchApplyError> {
        daruda_config::apply_settings_patch_to_if_unchanged(patch, expected, &self.path)
    }

    fn reset_if_unchanged(
        &self,
        default: &SettingsPatch,
        expected: &Config,
    ) -> Result<Config, daruda_config::SettingsPatchApplyError> {
        daruda_config::reset_settings_field_to_if_unchanged(default, expected, &self.path)
    }
}

impl Global for SettingsStore {}

impl Default for SettingsStore {
    fn default() -> Self {
        Self {
            user: Arc::new(fresh_user_config()),
            writer: ConfigWriter::default(),
        }
    }
}

/// The user layer a fresh store starts from.
///
/// Defaults rather than the file in a test process, for the reason
/// [`ConfigWriter::default`] gives: a test must not depend on which switches
/// the developer running it has on.
fn fresh_user_config() -> Config {
    #[cfg(any(test, feature = "test-support"))]
    if daruda_core::isolation::isolated() {
        return Config::default();
    }
    Config::load()
}

impl SettingsStore {
    /// Idempotent initializer for production and test fixtures.
    pub fn init(cx: &mut App) {
        if !cx.has_global::<SettingsStore>() {
            cx.set_global(Self::default());
        }
    }

    /// Read-only access to the live Global; panics if [`Self::init`] never ran.
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Live user-layer snapshot.
    pub fn user(&self) -> &Config {
        &self.user
    }

    /// Cheap shared user-config clone for handlers outliving this borrow.
    pub fn user_arc(&self) -> Arc<Config> {
        self.user.clone()
    }

    /// Replace the cached user layer with a fresh config from disk.
    pub fn reload_user(&mut self) {
        self.user = Arc::new(Config::load_from(&self.writer.path));
    }

    /// Persist one field or structural catalog against the latest TOML, then
    /// publish the exact config that was written.
    pub fn apply_patch(
        &mut self,
        patch: SettingsPatch,
    ) -> Result<(), daruda_config::ConfigFileError> {
        let next = self.writer.write(&patch)?;
        self.user = Arc::new(next);
        Ok(())
    }

    /// Settings-window form of [`Self::apply_patch`]. The writer compares the
    /// addressed field with `expected` in the document it actually read, so a
    /// watcher debounce cannot hide a same-field external edit.
    pub fn apply_patch_if_unchanged(
        &mut self,
        patch: SettingsPatch,
        expected: &Config,
    ) -> Result<(), daruda_config::SettingsPatchApplyError> {
        match self.writer.write_if_unchanged(&patch, expected) {
            Ok(next) => {
                self.user = Arc::new(next);
                Ok(())
            }
            Err(error @ daruda_config::SettingsPatchApplyError::Conflict(_)) => {
                // The writer observed a newer valid document than this cache.
                // Publish it immediately so the conflict banner's "Use
                // external value" action does not wait for watcher debounce.
                self.reload_user();
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    /// [`Self::apply_patch_if_unchanged`] that deletes the field's key instead
    /// of writing `default`'s value. See
    /// [`daruda_config::reset_settings_field_to_if_unchanged`].
    pub fn reset_field_if_unchanged(
        &mut self,
        default: SettingsPatch,
        expected: &Config,
    ) -> Result<(), daruda_config::SettingsPatchApplyError> {
        match self.writer.reset_if_unchanged(&default, expected) {
            Ok(next) => {
                self.user = Arc::new(next);
                Ok(())
            }
            Err(error @ daruda_config::SettingsPatchApplyError::Conflict(_)) => {
                self.reload_user();
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    /// Publish `cfg` without writing it, for a screenshot scenario whose
    /// subject needs a switch the capture profile has off. Nothing reaches
    /// disk, so a capture cannot rewrite the profile's `config.toml`.
    #[cfg(feature = "screenshot")]
    pub fn override_user_for_shot(&mut self, cfg: Config) {
        self.user = Arc::new(cfg);
    }

    /// Replace the user layer for tests; production uses reload/patch paths.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn set_user_for_testing(&mut self, cfg: Config) {
        let temp_dir = tempfile::tempdir().expect("settings test tempdir");
        let path = temp_dir.path().join("config.toml");
        // A fixture, not a save: serde writes every field of `cfg`, so the file
        // and the published layer agree on all of them. Saves go through
        // `daruda_config`'s per-key writer.
        let text = toml::to_string(&cfg).expect("serialize settings test config");
        std::fs::write(&path, text).expect("settings test config");
        // The catalog is read back: load promotes a custom entry that matches a
        // preset into a reference, and a live store only ever holds the loaded
        // form — kept as given, it would conflict with its own file.
        let agents = daruda_config::load_strict(&path)
            .expect("settings test config reads back")
            .agents;
        self.user = Arc::new(Config { agents, ..cfg });
        self.writer.path = path;
        self.writer._temp_dir = Some(temp_dir);
    }

    /// The temp `config.toml` a test store writes through. Lets a test
    /// corrupt that file to drive the persistence-failure branch of
    /// [`Self::apply_patch`] without a fake writer.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn writer_path_for_testing(&self) -> &Path {
        &self.writer.path
    }
}

#[cfg(test)]
mod tests;
