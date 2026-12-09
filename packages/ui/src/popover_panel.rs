//! Viewport sizing shared by anchored editors and status-bar panels.

use gpui::{Div, Pixels, Size, Window, div, prelude::*, px, size};

#[derive(Clone, Copy)]
pub struct PanelLimits {
    pub width: f32,
    pub max_height: f32,
    pub min_height: f32,
    pub margin: f32,
    /// Total horizontal/vertical space owned by the popover border and padding.
    pub chrome: f32,
}

impl PanelLimits {
    pub fn outer_size(self, viewport: Size<Pixels>, below: Option<Pixels>) -> Size<Pixels> {
        let available_w = (f32::from(viewport.width) - 2.0 * self.margin).max(0.0);
        let available_h = (f32::from(viewport.height) - 2.0 * self.margin).max(0.0);
        let room = below.map_or(available_h, |top| {
            (f32::from(viewport.height - top) - self.margin).max(0.0)
        });
        let floor = self.min_height.min(available_h);
        size(
            px(self.width.min(available_w).max(0.0)),
            px(self
                .max_height
                .min(room.max(floor))
                .min(available_h)
                .max(0.0)),
        )
    }
}

pub fn popover_panel(window: &Window, limits: PanelLimits, below: Option<Pixels>) -> Div {
    let outer = limits.outer_size(window.viewport_size(), below);
    div()
        .w(px((f32::from(outer.width) - limits.chrome).max(0.0)))
        .max_h(px((f32::from(outer.height) - limits.chrome).max(0.0)))
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
}

#[cfg(test)]
mod tests;
