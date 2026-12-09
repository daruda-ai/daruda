//! Per-section body renderers for `SettingsView`.
//!
//! Each method here builds the form for one [`BuiltinSection`] page.
//! `render::render_section_body` matches on the active section and
//! dispatches to the appropriate method. Adding a new section:
//! method here + match arm in `render::render_section_body` +
//! sidebar nav row.
//!
//! The Agent, Plugin, and Session Hosts sections live in the [`agent`] /
//! [`plugin`] / [`session_hosts`] submodules; their `impl SettingsView`
//! blocks extend the same type through the standard sibling-module pattern.
//! [`agent_vocabulary`] and [`agent_transcript`] are the Agent section's
//! option-sourcing halves — where a catalog row's mode / model pickers and its
//! Fold / Recent steps / Filter pickers get their choices. [`agent_env`] is
//! the pure text ↔ value mapping behind its Environment field.

mod about;
mod accounts;
mod agent_catalog;
pub(super) mod agent_env;
pub(super) mod agent_transcript;
pub(super) mod agent_vocabulary;
mod basic;
pub(super) use basic::status_bar_item_label;
pub(super) mod orchestrator;
pub(super) mod plugin;
mod session_hosts;

use crate::presentation::{card, card_content};
use crate::strings as s;
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::system_info::redact_home;
use daruda_ui::theme;
use gpui::{AnyElement, ClickEvent, IntoElement, div, prelude::*, px};

use super::{SettingsView, settings_button as button};

impl SettingsView {
    pub(super) fn render_keymap(&self, cx: &mut gpui::Context<Self>) -> AnyElement {
        Self::render_placeholder(
            s::settings::section_keymap(),
            s::settings::placeholder_keymap(),
            cx,
        )
    }

    /// Shared body for sections that have no GUI yet — shows the
    /// section header + an explanation pointing the user at the
    /// config file, plus a button to open it directly.
    fn render_placeholder(
        header: impl Into<gpui::SharedString>,
        body: impl Into<gpui::SharedString>,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let body_color = theme::current(cx).text_primary;
        card(header, cx)
            .child(card_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::MODAL_PANEL_GAP))
                    .child(
                        div()
                            .text_size(px(theme::MODAL_BODY_FONT_SIZE))
                            .text_color(body_color)
                            .child(body.into()),
                    )
                    .child(Self::render_open_config_button(cx)),
            ))
            .into_any_element()
    }

    /// "Open Config File" button — creates the config directory if
    /// missing, then opens `config.toml` in the user's default editor
    /// for the file type. Used by [`render_placeholder`] (sections with no
    /// GUI yet); the sidebar carries the same action for every page.
    fn render_open_config_button(cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().flex().flex_row().child(
            button("settings-open-config", s::settings::open_config_file()).on_click(cx.listener(
                |this, _: &ClickEvent, _window, cx| {
                    this.open_config_file(cx);
                },
            )),
        )
    }

    /// Hand `config.toml` to the user's editor, creating its directory first.
    pub(crate) fn open_config_file(&mut self, cx: &mut gpui::Context<Self>) {
        self.open_config_file_with(|dir| std::fs::create_dir_all(dir), cx);
    }

    /// [`Self::open_config_file`] with the directory step supplied by the
    /// caller — the real one addresses `config_path()`, and the success branch
    /// hands a URL to the OS, neither of which a test may do.
    ///
    /// Returns whether the file was handed over. A failed directory step stops
    /// there: the path cannot name a file, so opening it would show the user an
    /// editor doing nothing instead of the reason.
    pub(crate) fn open_config_file_with(
        &mut self,
        ensure_dir: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        let path = daruda_config::config_path();
        if let Some(parent) = path.parent()
            && let Err(e) = ensure_dir(parent)
        {
            self.report_section_error(
                s::settings::err_open_config(e.to_string()),
                ErrorReport::new(crate::strings::error::create_config_dir_failed())
                    .severity(ErrorSeverity::Warning)
                    .from_error(&e)
                    .at(file!(), line!())
                    .with_context("path", redact_home(parent))
                    .dedup("config.mkdir"),
                cx,
            );
            return false;
        }
        let url = match daruda_core::file_url::from_local_path(&path) {
            Some(url) => url,
            None => {
                let error = std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Config path cannot be represented as a file URL",
                );
                self.report_section_error(
                    s::settings::err_open_config(error.to_string()),
                    ErrorReport::new("Config file URL could not be created")
                        .severity(ErrorSeverity::Warning)
                        .from_error(&error)
                        .at(file!(), line!())
                        .with_context("path", redact_home(&path))
                        .dedup("config.file_url"),
                    cx,
                );
                return false;
            }
        };
        cx.open_url(&url);
        true
    }
}
