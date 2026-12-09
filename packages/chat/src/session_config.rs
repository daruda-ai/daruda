//! What the connected agent advertises about how a session runs.
//!
//! Session modes, select config options (model / effort / …), and slash
//! commands share one lifecycle: each is established by `Connected`, replaced
//! wholesale by its own [`daruda_acp::AcpEvent`], and cleared together when the
//! session is torn down. Grouping them gives that lifecycle a single owner —
//! a teardown resets one field instead of remembering three — and gives the
//! derivations the render and ops layers need a home next to the data instead
//! of open-coded at each call site.

use daruda_acp::{
    ConfigOptionKindView, ConfigOptionView, ConfigValueView, ModeStateView, SlashCommand,
};

use super::agent_chat_helpers::next_mode_id;

/// The agent-advertised configuration of one live session.
#[derive(Default)]
pub struct SessionConfig {
    /// Session modes and which one is active. `None` until the session
    /// connects, or when the agent does not advertise modes. Replaced wholesale
    /// on `ModeChanged` — `daruda_acp` reconciles the protocol's two mode
    /// channels so this is the host's only mode mirror.
    pub(super) modes: Option<ModeStateView>,
    /// Select config options advertised by the agent, replaced wholesale on
    /// `ConfigOptionsChanged`. Never carries a `Mode`-category option:
    /// `daruda_acp` strips it, since [`Self::modes`] already holds that fact.
    pub(crate) config_options: Vec<ConfigOptionView>,
    /// Slash commands the agent advertises, replaced wholesale on
    /// `AvailableCommandsChanged`.
    pub(crate) available_commands: Vec<SlashCommand>,
}

impl SessionConfig {
    /// The slash command the agent advertises under `name`, if any.
    pub fn slash_command(&self, name: &str) -> Option<&SlashCommand> {
        self.available_commands.iter().find(|c| c.name == name)
    }

    pub fn available_commands(&self) -> &[SlashCommand] {
        &self.available_commands
    }

    /// The advertised options that get an input-dock chip: everything except
    /// those whose `description` exactly matches an entry of
    /// `hidden_descriptions` (the user's
    /// `[agent] hidden_config_option_descriptions` config). Presentation-only —
    /// `config_options` keeps the full set, so agent pushes and the
    /// optimistic write path are unaffected.
    ///
    /// Matches on description rather than id because that is where an adapter
    /// carries availability nuance (e.g. Claude's Fast mode folds an
    /// unavailability reason into the description, and only the reason-less
    /// text is worth hiding). An option without a description never matches.
    pub fn config_options_for_chips(
        &self,
        hidden_descriptions: &[String],
    ) -> Vec<ConfigOptionView> {
        self.config_options
            .iter()
            .filter(|o| {
                o.description
                    .as_ref()
                    .is_none_or(|d| !hidden_descriptions.iter().any(|h| h == d))
            })
            .cloned()
            .collect()
    }

    /// The mode state the mode chip renders, or `None` when there is nothing to
    /// show — an agent without modes, or one advertising an empty list (which
    /// can't be displayed or cycled).
    pub fn mode_for_chip(&self) -> Option<&ModeStateView> {
        self.modes.as_ref().filter(|m| !m.available.is_empty())
    }

    /// `id` of the mode the session is in, when the agent advertises modes.
    pub fn current_mode_id(&self) -> Option<&str> {
        self.modes.as_ref().map(|m| m.current.as_str())
    }

    /// Display name of the mode the session is in. Falls back to `None` when
    /// the agent reports a mode absent from its advertised list — it stays
    /// authoritative about `current`, so the id can lead the list by an update.
    pub fn current_mode_name(&self) -> Option<&str> {
        let modes = self.modes.as_ref()?;
        modes
            .available
            .iter()
            .find(|m| m.id == modes.current)
            .map(|m| m.name.as_str())
    }

    /// The mode the Shift+Tab cycle advances to, or `None` when there is
    /// nothing to cycle (fewer than two advertised modes).
    pub fn next_mode_id(&self) -> Option<String> {
        self.modes.as_ref().and_then(next_mode_id)
    }

    /// Point the chip at `mode_id` before the agent confirms, so the selection
    /// reads as immediate; a `ModeChanged` replaces the whole state if the
    /// agent disagrees. No-op for an agent without modes.
    pub(super) fn set_current_mode_optimistically(&mut self, mode_id: String) {
        if let Some(m) = &mut self.modes {
            m.current = mode_id;
        }
    }

    /// The config-option counterpart of [`Self::set_current_mode_optimistically`]:
    /// show the picked value before the agent replies with the updated set.
    /// No-op when the agent advertises no such option.
    pub(super) fn set_option_value_optimistically(
        &mut self,
        config_id: &str,
        value: &ConfigValueView,
    ) {
        let Some(opt) = self.config_options.iter_mut().find(|o| o.id == config_id) else {
            return;
        };
        // A value of the wrong shape for the option's kind is dropped rather
        // than coerced: the agent would reject it anyway, and showing it would
        // leave the chip lying until the reply arrives.
        match (&mut opt.kind, value) {
            (ConfigOptionKindView::Select { current_value, .. }, ConfigValueView::Id(id)) => {
                *current_value = id.clone();
            }
            (ConfigOptionKindView::Boolean { current_value }, ConfigValueView::Bool(b)) => {
                *current_value = *b;
            }
            _ => {}
        }
    }
}

/// The model axis of an advertised option set: the `Model`-category select's
/// option id, its current value, and its choices. `None` when the agent
/// advertises no model select — a boolean in that category is not a model list.
/// The one place that decides which option *is* the model.
pub fn model_select(
    options: &[daruda_acp::ConfigOptionView],
) -> Option<(&str, &str, &[daruda_acp::ConfigChoiceView])> {
    options
        .iter()
        .filter(|o| o.category == daruda_acp::ConfigOptionCategoryView::Model)
        .find_map(|o| match &o.kind {
            daruda_acp::ConfigOptionKindView::Select {
                current_value,
                options,
            } => Some((o.id.as_str(), current_value.as_str(), options.as_slice())),
            daruda_acp::ConfigOptionKindView::Boolean { .. } => None,
        })
}

#[cfg(test)]
mod tests;
