//! Re-export of `gpui_component`'s tree-sitter language registry.
//!
//! Application code must never import `gpui_component::*` directly
//! (see `crate::ui` module docs); this is the sanctioned access point
//! for the syntax-highlighting language data.
//!
//! Only the GPUI-free *data* types are re-exported: [`LanguageRegistry`]
//! (a process-wide singleton keyed by *language name*) and
//! [`LanguageConfig`] itself, which carries the `tree_sitter::Language`
//! and the bundled `highlights` query string. `LanguageRegistry::language()`
//! takes no `App`/`Window`, so it is safe to call on `background_executor`.
//!
//! The gpui_component `SyntaxHighlighter` is intentionally **not**
//! re-exported: it is `Rope`-based and emits `gpui::HighlightStyle`
//! (theme-coupled, GPUI-side). The file viewer runs its own GPUI-free
//! highlighting over `tree-sitter-highlight` using the data below.
//!
//! [`language_for_extension`] is the single file-extension → language
//! resolver for every highlighting surface (raw file viewer, diff viewer,
//! agent-chat diff cards). It layers this registry's *capability* over the
//! extension → language *identity* in `daruda_core::language`, which the
//! GPUI-free protocol crate shares. [`language_for_name`] is the same
//! capability check for a caller that already holds a canonical language name
//! (a fenced code block's token) instead of an extension.

use gpui::SharedString;

pub use gpui_component::highlighter::{LanguageConfig, LanguageRegistry};

/// How many times a language's tree-sitter queries have been compiled since
/// process start.
///
/// Compiling them is expensive and the vendored highlighter caches the result
/// per language, so this stops growing once a language has been seen.
/// Re-exported for the regression test that pins that property
/// (`workspace::tests::agent_switch_cost`).
pub use gpui_component::highlighter::query_compilations;

/// Registry name of the no-op language. Its highlight query is empty, so
/// the highlighter parses nothing and the text renders in the editor's
/// base foreground.
pub const PLAIN_LANGUAGE: &str = "text";

/// Resolve a file extension to the canonical registry language name that
/// can actually highlight it, falling back to [`PLAIN_LANGUAGE`].
///
/// The extension → language *identity* lives in
/// [`daruda_core::language`], shared with the GPUI-free protocol crate.
/// This function adds the half that only the app can answer: whether the
/// registry can colour that language.
///
/// The capability check cannot be skipped. `LanguageRegistry::language`
/// never returns `None` — an unknown name falls through to the plain
/// config — and several languages are registered with a grammar but an
/// empty highlight query (their upstream crate exports none). So the
/// answer is non-plain only when a non-empty query backs it.
///
/// Returns the config's own `name`, not the input, so callers always hold
/// a canonical identifier (`"rs"` in → `"rust"` out).
pub fn language_for_extension(ext: &str) -> SharedString {
    daruda_core::language::from_extension(ext)
        .map_or_else(|| SharedString::from(PLAIN_LANGUAGE), language_for_name)
}

/// Resolve an already-canonical language *name* to one the registry can
/// actually highlight, falling back to [`PLAIN_LANGUAGE`].
///
/// [`language_for_extension`]'s sibling for callers holding a language name
/// rather than an extension — e.g. a fenced code block's language token, which
/// `daruda_acp::output_highlight` injected from the read target's extension.
/// The capability check is the same and cannot be skipped (see
/// [`highlightable_config`]).
pub fn language_for_name(name: &str) -> SharedString {
    highlightable_config(name)
        .map(|config| config.name)
        .unwrap_or_else(|| SharedString::from(PLAIN_LANGUAGE))
}

/// The registry entry for `name`, when it carries a non-empty highlight
/// query. `LanguageRegistry::language` answers *every* name — an unknown one
/// falls through to the plain config — so the query check is what makes
/// `None` mean "this cannot be coloured".
pub fn highlightable_config(name: &str) -> Option<LanguageConfig> {
    LanguageRegistry::singleton()
        .language(name)
        .filter(|config| !config.highlights.trim().is_empty())
}

#[cfg(test)]
mod tests;
