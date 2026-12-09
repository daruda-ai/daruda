use super::*;

const MAC: FrameFacts = FrameFacts {
    os_draws_caption: true,
    server_decorated: false,
};
const CSD: FrameFacts = FrameFacts {
    os_draws_caption: false,
    server_decorated: false,
};
const SSD: FrameFacts = FrameFacts {
    os_draws_caption: false,
    server_decorated: true,
};

/// The whole point of taking facts rather than reading `cfg!`: every arm
/// is reachable from whichever host runs the suite.
#[test]
fn only_an_undecorated_window_draws_its_own_chrome() {
    let cases = [
        (MAC, TitleBarChrome::Native, "macOS draws traffic lights"),
        (CSD, TitleBarChrome::Client, "no caption, no compositor"),
        (
            SSD,
            TitleBarChrome::ServerDecorated,
            "a server-decorated window already has controls",
        ),
    ];
    for (facts, expected, why) in cases {
        assert_eq!(chrome_for(facts), expected, "{why}");
    }
}

/// Windows is the only platform whose hit-test callback is wired up; every
/// other one needs the app to run the action.
#[test]
fn only_windows_lets_the_os_run_the_controls() {
    assert_eq!(control_tier(true), ControlTier::Hitbox);
    assert_eq!(control_tier(false), ControlTier::Handlers);
}

#[test]
fn is_client_tracks_the_kind() {
    assert!(WindowChrome::new(CSD, false).is_client());
    assert!(!WindowChrome::new(MAC, false).is_client());
    assert!(!WindowChrome::new(SSD, false).is_client());
}

#[test]
fn only_macos_reserves_space_for_traffic_lights() {
    use crate::ui::theme;

    for (facts, is_windows, expected) in [
        (MAC, false, theme::TRAFFIC_LIGHT_WIDTH),
        (CSD, true, theme::CLIENT_CHROME_INSET),
        (CSD, false, theme::CLIENT_CHROME_INSET),
        (SSD, false, theme::CLIENT_CHROME_INSET),
    ] {
        assert_eq!(
            WindowChrome::new(facts, is_windows).leading_inset(),
            expected,
            "{facts:?}, is_windows={is_windows}",
        );
    }
}
