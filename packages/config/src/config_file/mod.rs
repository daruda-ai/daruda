//! The config file on disk: its path, reading, the atomic write, and the
//! Settings save path (one field at a time).

mod catalog_tables;
mod error;
mod field_patch;
mod sections;

use std::{io::Write as _, path::PathBuf};

use crate::{Config, SettingsPatch, telegram};
use catalog_tables::remove_legacy_agent_keys_from;
pub use error::{ConfigFileError, SettingsPatchApplyError};
use field_patch::patch_settings_document;
use sections::migrate_legacy_keys;
pub(crate) use sections::patch_section;

/// Resolve the config file path — the compatibility data directory used by
/// workspaces and other persisted files
/// (`daruda_store::persistence::default_data_dir`): the release build
/// keeps the un-suffixed `daruda/config.toml`, while a debug build or any
/// `DARUDA_PROFILE`-named run (tests, staging, etc.) gets its own
/// `daruda-<profile>/config.toml`, isolated from the release file.
pub fn config_path() -> PathBuf {
    daruda_store::persistence::default_data_dir().join("config.toml")
}

/// Apply one Settings UI change against the latest on-disk document.
///
/// Only the addressed TOML key (or structural catalog) is rewritten, so an
/// open Settings window cannot overwrite unrelated changes made after it was
/// opened. The returned config is parsed from the exact document written and
/// is suitable for replacing an in-memory settings cache.
pub fn apply_settings_patch(patch: &SettingsPatch) -> Result<Config, ConfigFileError> {
    apply_settings_patch_to(patch, &config_path())
}

/// Path-aware form of [`apply_settings_patch`] for tests and alternate stores.
pub fn apply_settings_patch_to(
    patch: &SettingsPatch,
    path: &std::path::Path,
) -> Result<Config, ConfigFileError> {
    write_patch(patch, path, WriteMode::Set, |_| Ok(()))
}

/// Apply `patch` only when its field still matches `expected` in the latest
/// on-disk document. Unrelated changes are retained and retried if the file
/// changes again while the replacement is being prepared.
pub fn apply_settings_patch_to_if_unchanged(
    patch: &SettingsPatch,
    expected: &Config,
    path: &std::path::Path,
) -> Result<Config, SettingsPatchApplyError> {
    write_patch(
        patch,
        path,
        WriteMode::Set,
        unchanged_since(patch, expected),
    )
}

/// Return one field to its default by deleting its key, so the file tracks a
/// future change to the default instead of pinning today's value. `default`
/// is that field's patch built from `Config::default()`; it names the field
/// and gives the in-memory value. Refused like a write when the field moved
/// on disk since `expected` was read.
pub fn reset_settings_field_to_if_unchanged(
    default: &SettingsPatch,
    expected: &Config,
    path: &std::path::Path,
) -> Result<Config, SettingsPatchApplyError> {
    write_patch(
        default,
        path,
        WriteMode::Remove,
        unchanged_since(default, expected),
    )
}

/// The guard that refuses a write once `patch`'s field moved on disk since
/// `expected` was read.
fn unchanged_since<'a>(
    patch: &'a SettingsPatch,
    expected: &'a Config,
) -> impl Fn(&Config) -> Result<(), SettingsPatchApplyError> + 'a {
    move |on_disk| {
        if patch.field_changed_between(expected, on_disk) {
            Err(SettingsPatchApplyError::Conflict(patch.field()))
        } else {
            Ok(())
        }
    }
}

/// Whether a write sets the field's key or removes it.
#[derive(Clone, Copy)]
enum WriteMode {
    Set,
    Remove,
}

/// Remove the key a dotted `path` names, leaving its tables in place.
fn remove_key_path(doc: &mut toml_edit::DocumentMut, path: &str) {
    let mut parts: Vec<&str> = path.split('.').collect();
    let Some(key) = parts.pop() else { return };
    let mut table: &mut dyn toml_edit::TableLike = doc.as_table_mut();
    for part in parts {
        match table
            .get_mut(part)
            .and_then(toml_edit::Item::as_table_like_mut)
        {
            Some(next) => table = next,
            None => return,
        }
    }
    table.remove(key);
}

/// The one config writer: re-read the file, let `guard` refuse against what is
/// on disk, edit only `patch`'s key, and replace the file atomically. Generic
/// over the error so an unguarded write cannot report a conflict.
fn write_patch<E: From<ConfigFileError>>(
    patch: &SettingsPatch,
    path: &std::path::Path,
    mode: WriteMode,
    guard: impl Fn(&Config) -> Result<(), E>,
) -> Result<Config, E> {
    const MAX_WRITE_ATTEMPTS: usize = 8;

    for _ in 0..MAX_WRITE_ATTEMPTS {
        let existing = read_config_text(path)?;
        let mut doc: toml_edit::DocumentMut = existing.parse().map_err(ConfigFileError::Syntax)?;
        let mut config = parse_config_text(&existing)?;
        guard(&config)?;

        patch.apply_to(&mut config);
        config.clamp();
        migrate_legacy_keys(&mut doc, patch.field());
        match mode {
            WriteMode::Set => patch_settings_document(&mut doc, &config, patch),
            WriteMode::Remove => remove_key_path(&mut doc, patch.field().path()),
        }
        remove_legacy_agent_keys_from(&mut doc, &config);

        let reload = |doc: &toml_edit::DocumentMut| {
            let text = doc.to_string();
            let mut written = deserialize_config(&text).map_err(ConfigFileError::Reload)?;
            written.clamp();
            Ok::<_, ConfigFileError>((text, written))
        };
        let (mut text, mut written) = reload(&doc)?;
        // A reset must land on the default. If a spelling this function does
        // not know still feeds the field, write the default instead.
        if matches!(mode, WriteMode::Remove) && patch.field_changed_between(&written, &config) {
            patch_settings_document(&mut doc, &config, patch);
            (text, written) = reload(&doc)?;
        }
        if write_config_text_atomic(path, &text, &existing)? {
            return Ok(written);
        }
    }

    Err(ConfigFileError::Contended.into())
}

fn read_config_text(path: &std::path::Path) -> Result<String, ConfigFileError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(ConfigFileError::io("read config")(error)),
    }
}

pub(crate) fn deserialize_config(text: &str) -> Result<Config, toml::de::Error> {
    let mut document = toml::from_str::<toml::Table>(text)?;
    telegram::migrate_legacy_timing(&mut document);
    // Read here and nowhere else: no save rewrites `[telegram]`, so older
    // builds can still read it.
    let legacy_telegram = document
        .remove("telegram")
        .map(toml::Value::try_into::<telegram::LegacyTelegramConfig>)
        .transpose()?;
    let mut config: Config = document.try_into()?;
    // Synthesized on every load while `[telegram]` remains and `[remote]`
    // holds no Telegram channel. Saves write that channel only once it differs
    // from this synthesis (`remote::patch_document`); removing a written one
    // by hand brings the synthesized one back.
    if let Some(legacy) = legacy_telegram {
        config.remote.adopt_legacy_telegram(&legacy);
    }
    Ok(config)
}

/// Load `path` as a save would read it: a missing file is the defaults, but
/// a file that does not parse is an error rather than silently the defaults
/// as [`Config::load_from`] makes it.
pub fn load_strict(path: &std::path::Path) -> Result<Config, ConfigFileError> {
    parse_config_text(&read_config_text(path)?)
}

fn parse_config_text(text: &str) -> Result<Config, ConfigFileError> {
    let mut config = if text.trim().is_empty() {
        Config::default()
    } else {
        deserialize_config(text).map_err(ConfigFileError::InvalidSettings)?
    };
    config.clamp();
    Ok(config)
}

fn config_write_path(path: &std::path::Path) -> Result<PathBuf, ConfigFileError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => daruda_core::path::canonicalize(path)
            .map_err(ConfigFileError::io("resolve config symlink")),
        Ok(_) => Ok(path.to_path_buf()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path.to_path_buf()),
        Err(error) => Err(ConfigFileError::io("inspect config path")(error)),
    }
}

/// Write a prepared document atomically. Return `Ok(false)` if the logical
/// config path no longer holds `expected` once the temporary file is ready, so
/// the caller can rebuild its patch from the new contents.
fn write_config_text_atomic(
    path: &std::path::Path,
    text: &str,
    expected: &str,
) -> Result<bool, ConfigFileError> {
    let write_path = config_write_path(path)?;
    let parent = write_path
        .parent()
        .ok_or(ConfigFileError::NoParentDirectory)?;
    std::fs::create_dir_all(parent).map_err(ConfigFileError::io("create config dir"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .map_err(ConfigFileError::io("create temporary config"))?;
    temp.write_all(text.as_bytes())
        .map_err(ConfigFileError::io("write temporary config"))?;
    temp.flush()
        .map_err(ConfigFileError::io("flush temporary config"))?;
    if let Ok(metadata) = std::fs::metadata(&write_path) {
        temp.as_file()
            .set_permissions(metadata.permissions())
            .map_err(ConfigFileError::io("preserve config permissions"))?;
    }
    daruda_core::path::sync_file(temp.as_file())
        .map_err(ConfigFileError::io("sync temporary config"))?;
    if read_config_text(path)? != expected {
        return Ok(false);
    }
    daruda_core::path::persist(temp, &write_path).map_err(ConfigFileError::io("replace config"))?;
    Ok(true)
}
