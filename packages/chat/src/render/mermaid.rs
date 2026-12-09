//! Mermaid diagram embeds for the chat transcript: the shared card chrome
//! (translucent tint + hairline, matching tool cards / code blocks), the
//! markdown `code_block_render` hook, and the hover zoom / copy affordances.
//! The diagram bitmap itself is also clickable, opening the same lightbox
//! as the zoom button — the button stays for discoverability (icon +
//! hover reveal) and to keep a target that isn't the whole card.
//! Shared by the assistant prose body and tool-output markdown.

use gpui::{AnyElement, App, ElementId, IntoElement, SharedString, Window, div, prelude::*, px};

use super::MermaidImages;
use crate::agent_chat_helpers::mermaid_key;
use crate::strings as s;
use daruda_ui::CachedImage;
use daruda_ui::theme;
use daruda_ui::{copy_button, icons};

/// The `code_block_render` hook for a chat markdown body: replace a
/// ```mermaid fence with its cached diagram card, leaving every other code
/// block (and a not-yet-rasterized mermaid fence) to the default code
/// rendering by returning `None`.
pub(super) fn mermaid_code_block_render(
    mermaid_images: &MermaidImages,
    dim: f32,
) -> impl Fn(&str, &str, &mut gpui::Window, &mut gpui::App) -> Option<AnyElement> + Send + Sync + 'static
{
    let images = mermaid_images.clone();
    move |lang, source, _window, cx| mermaid_fence_element(&images, lang, source, dim, cx)
}

/// Shared mermaid-fence branch for both markdown hooks (assistant prose and
/// tool-output): `None` unless `lang == "mermaid"` and its rasterized image is
/// already cached (a not-yet-rasterized fence falls through to the caller's
/// own default rendering). Keyed by the host appearance — the same source
/// `reconcile_mermaid` keys inserts by (see `AgentChatView::host_is_dark`).
pub(super) fn mermaid_fence_element(
    images: &MermaidImages,
    lang: &str,
    source: &str,
    dim: f32,
    cx: &App,
) -> Option<AnyElement> {
    if lang != "mermaid" {
        return None;
    }
    let dark = !daruda_ui::theme::agent_chat_syntax_is_light(cx);
    let key = mermaid_key(source, dark);
    let image = images.lock().ok()?.get(&key).cloned()?;
    Some(mermaid_diagram_card(key, source, &image, dim, cx))
}

/// One diagram embed: the card chrome (same tint/hairline/radius family as
/// the tool cards and the user bubble), the bitmap, and the hover-revealed
/// zoom (opens the lightbox) and copy-source buttons. The diagram canvas is
/// transparent, so the card tint shows through it.
pub(super) fn mermaid_diagram_card(
    key: u64,
    source: &str,
    image: &CachedImage,
    dim: f32,
    cx: &App,
) -> AnyElement {
    let group = SharedString::from(format!("mermaid-{key}"));
    let image_for_click = image.clone();
    div()
        .relative()
        .group(group.clone())
        .mb(px(theme::AGENT_CHAT_DIAGRAM_GAP))
        .p(px(theme::AGENT_CHAT_DIAGRAM_PAD))
        .rounded(px(theme::AGENT_CHAT_INPUT_RADIUS))
        .bg(theme::dim_toward_gray(theme::agent_chat_tint(cx), dim))
        .border_1()
        .border_color(theme::dim_toward_gray(
            theme::agent_chat_border_tint(cx),
            dim,
        ))
        .child(
            div()
                .id(SharedString::from(format!("mermaid-open-{key}")))
                .debug_selector(|| format!("mermaid-open-{key}"))
                // Sized to the bitmap, not stretched to the card: the blank
                // strip beside a narrow diagram is not part of the diagram, so
                // clicking it must not open the lightbox. `max_w_full` keeps a
                // diagram wider than the card shrinking with its image.
                .w(px(image.logical_width()))
                .max_w_full()
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    super::image_lightbox::open(&image_for_click, window, cx);
                })
                .child(image.block_diagram()),
        )
        .child(DiagramActions {
            key,
            group,
            source: SharedString::from(source.to_owned()),
            image: image.clone(),
            surface: theme::PaneSurfaceTokens::agent_chat(cx).dimmed(dim),
        })
        .into_any_element()
}

/// The card's hover-revealed zoom + copy row.
///
/// A `RenderOnce` wrapper because [`daruda_ui::copy_button`] needs a
/// `&mut Window` and [`mermaid_diagram_card`] is an `&App`-only builder — the
/// same shape `super::embed::CopyOverlay` uses for the embed copy button.
#[derive(IntoElement)]
struct DiagramActions {
    key: u64,
    group: SharedString,
    source: SharedString,
    image: CachedImage,
    surface: theme::PaneSurfaceTokens,
}

impl RenderOnce for DiagramActions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.key;
        div()
            .debug_selector(|| format!("mermaid-actions-{key}"))
            .absolute()
            .top_1()
            .right_1()
            .flex()
            .flex_row()
            .gap_1()
            .invisible()
            .group_hover(self.group, |s| s.visible())
            .child(
                daruda_ui::button_icon_on_surface(
                    SharedString::from(format!("mermaid-zoom-{key}")),
                    icons::EXPAND,
                    &self.surface,
                    cx,
                )
                .tooltip(s::agent_chat::diagram_zoom())
                .on_click(move |_, window, cx| {
                    // This row floats over the diagram, and gpui hit-tests
                    // every hitbox under the pointer — without this the
                    // button also runs the diagram's own open handler and
                    // stacks a second lightbox. `occlude()` would instead
                    // break the group hover this row's visibility depends
                    // on (`group_hover` resolves through the group
                    // hitbox), hiding the buttons on approach.
                    cx.stop_propagation();
                    super::image_lightbox::open(&self.image, window, cx);
                }),
            )
            // `copy_button` already stops propagation for the same reason, and
            // adds the ✓ feedback every other daruda copy affordance has.
            .child(daruda_ui::button_with_surface(
                copy_button(
                    ElementId::from(SharedString::from(format!("mermaid-copy-{key}"))),
                    self.source,
                    icons::icon(icons::COPY),
                    SharedString::from(s::agent_chat::diagram_copy()),
                    icons::icon(icons::CHECK),
                    SharedString::from(s::agent_chat::diagram_copied()),
                    window,
                    cx,
                ),
                &self.surface,
                cx,
            ))
    }
}

#[cfg(test)]
mod tests;
