//! Why reading or writing `config.toml` failed. Each message is the text the
//! Settings banner, toasts and logs show, so wording changes are visible.

use crate::SettingsFieldId;

/// Reading, parsing or atomically replacing `config.toml` failed.
#[derive(Debug, thiserror::Error)]
pub enum ConfigFileError {
    /// A filesystem step failed; `action` names it ("read config", ...).
    #[error("failed to {action}: {source}")]
    Io {
        action: &'static str,
        #[source]
        source: std::io::Error,
    },
    /// The existing file is not valid TOML, so it cannot be edited in place.
    #[error("existing config has a parse error: {0}")]
    Syntax(#[source] toml_edit::TomlError),
    /// The existing file is TOML but does not deserialize into a [`crate::Config`].
    #[error("existing config has invalid settings: {0}")]
    InvalidSettings(#[source] toml::de::Error),
    /// The edited document did not deserialize; nothing was written.
    #[error("written config could not be reloaded: {0}")]
    Reload(#[source] toml::de::Error),
    #[error("config path has no parent directory")]
    NoParentDirectory,
    /// Another writer replaced the file on every attempt.
    #[error("config changed repeatedly while settings were being saved")]
    Contended,
}

impl ConfigFileError {
    pub(super) fn io(action: &'static str) -> impl FnOnce(std::io::Error) -> Self {
        move |source| Self::Io { action, source }
    }
}

/// A Settings patch failed because the addressed field changed or persistence
/// itself failed. Callers use the conflict variant to offer an explicit choice
/// instead of treating a concurrent edit as an I/O error.
#[derive(Debug, thiserror::Error)]
pub enum SettingsPatchApplyError {
    #[error("{} changed before it could be saved", .0.path())]
    Conflict(SettingsFieldId),
    #[error(transparent)]
    Persistence(#[from] ConfigFileError),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Display text is what the Settings banner and toasts show.
    #[test]
    fn messages_keep_their_user_visible_wording() {
        let io = ConfigFileError::io("read config")(std::io::Error::other("denied"));
        assert_eq!(io.to_string(), "failed to read config: denied");
        assert!(std::error::Error::source(&io).is_some());
        let contended = SettingsPatchApplyError::from(ConfigFileError::Contended);
        assert_eq!(
            contended.to_string(),
            "config changed repeatedly while settings were being saved"
        );
        let conflict = SettingsPatchApplyError::Conflict(SettingsFieldId::TerminalFontSize);
        assert_eq!(
            conflict.to_string(),
            "font.terminal.size changed before it could be saved"
        );
    }
}
