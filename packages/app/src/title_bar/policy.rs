//! Who draws the window frame, and how a click on a control reaches its
//! action. Both answers are values, resolved once at window construction and
//! passed down — so the arm this host will never run still compiles, is unit
//! tested here, and can be driven into a capture (AGENTS.md "Prefer a value
//! over a `cfg`").
//!
//! Deliberately free of `gpui`: the caller converts `Decorations` to the
//! `server_decorated` fact, which is what makes every arm testable on macOS.

/// The two facts that decide who draws the frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FrameFacts {
    /// macOS keeps its traffic lights in a transparent title bar, so the OS
    /// still owns the frame even though `appears_transparent` is set.
    pub os_draws_caption: bool,
    /// The compositor draws its own controls — Linux without client-side
    /// decoration support. Drawing ours there would double them.
    pub server_decorated: bool,
}

/// Who draws the window's frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TitleBarChrome {
    /// macOS draws traffic lights inside the title bar. Reserve their space.
    Native,
    /// The compositor draws its own frame above the application's title bar.
    ServerDecorated,
    /// `appears_transparent` removed the caption and nothing replaced it, so
    /// the app owns drag, minimize, maximize and close.
    Client,
}

/// How a click on a window control reaches its action.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ControlTier {
    /// Windows answers `WM_NCHITTEST` from the hitboxes `window_control_area`
    /// registers and runs the action itself, Snap Layouts included. No click
    /// handler, and `start_window_move` is not implemented there.
    Hitbox,
    /// Linux discards that callback in both backends, so the app runs the
    /// action itself and drags with `start_window_move`.
    Handlers,
}

/// Everything the title bar needs to know about the platform, resolved once.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct WindowChrome {
    pub kind: TitleBarChrome,
    pub tier: ControlTier,
}

impl WindowChrome {
    pub(crate) fn new(facts: FrameFacts, is_windows: bool) -> Self {
        Self {
            kind: chrome_for(facts),
            tier: control_tier(is_windows),
        }
    }

    pub(crate) fn is_client(self) -> bool {
        self.kind == TitleBarChrome::Client
    }

    /// Space reserved before the first control: the traffic lights on macOS,
    /// a plain margin where the app draws its own chrome. One definition, so
    /// the workspace and the settings header cannot drift apart.
    pub(crate) fn leading_inset(self) -> f32 {
        if self.kind == TitleBarChrome::Native {
            crate::ui::theme::TRAFFIC_LIGHT_WIDTH
        } else {
            crate::ui::theme::CLIENT_CHROME_INSET
        }
    }
}

const fn chrome_for(facts: FrameFacts) -> TitleBarChrome {
    if facts.os_draws_caption {
        TitleBarChrome::Native
    } else if facts.server_decorated {
        TitleBarChrome::ServerDecorated
    } else {
        TitleBarChrome::Client
    }
}

const fn control_tier(is_windows: bool) -> ControlTier {
    if is_windows {
        ControlTier::Hitbox
    } else {
        ControlTier::Handlers
    }
}

#[cfg(test)]
mod tests;
