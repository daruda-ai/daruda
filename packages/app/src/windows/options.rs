//! Platform window options shared by every daruda window.

use gpui::{TitlebarOptions, WindowBackgroundAppearance, WindowOptions, point, px};

/// Shared titlebar options for every daruda window: transparent titlebar so
/// GPUI renders the full-bleed header bar, traffic lights at the standard
/// position defined in the theme.
fn build_titlebar_options() -> TitlebarOptions {
    TitlebarOptions {
        title: None,
        appears_transparent: true,
        traffic_light_position: Some(point(
            px(crate::ui::theme::TRAFFIC_LIGHT_X),
            px(crate::ui::theme::TRAFFIC_LIGHT_Y),
        )),
    }
}

pub(crate) fn build_window_options(config: &daruda_config::Config) -> WindowOptions {
    let mut opts = WindowOptions {
        titlebar: Some(build_titlebar_options()),
        app_id: Some(crate::surface::constants::AGENT_FACING_NAME.to_owned()),
        ..Default::default()
    };
    if config.window.opacity < 1.0 || config.window.blur {
        opts.window_background = if config.window.blur {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Transparent
        };
    }
    opts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_background_follows_opacity_and_blur() {
        let cases = [
            // (opacity, blur, expected, label)
            (
                1.0,
                false,
                WindowBackgroundAppearance::Opaque,
                "opaque default",
            ),
            (
                0.8,
                false,
                WindowBackgroundAppearance::Transparent,
                "translucent",
            ),
            (1.0, true, WindowBackgroundAppearance::Blurred, "blur alone"),
            (0.8, true, WindowBackgroundAppearance::Blurred, "blur wins"),
        ];
        for (opacity, blur, expected, label) in cases {
            let mut config = daruda_config::Config::default();
            config.window.opacity = opacity;
            config.window.blur = blur;
            let opts = build_window_options(&config);
            assert_eq!(opts.window_background, expected, "{label}");
            assert!(
                opts.titlebar.is_some_and(|t| t.appears_transparent),
                "{label}: the header bar draws under a transparent titlebar"
            );
        }
    }
}
