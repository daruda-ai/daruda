use super::*;
use gpui::TestAppContext;

#[gpui::test]
async fn an_uninstalled_tracker_reports_presence_rather_than_absence(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert_eq!(snapshot(cx), AwaySignal::HERE);
        // Observing without the global installed must not panic.
        observe(cx);
        assert_eq!(snapshot(cx), AwaySignal::HERE);
    });
}

#[gpui::test]
async fn install_is_idempotent_so_a_second_call_keeps_the_running_absence(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(TestPresenceSample {
            app_active: false,
            idle: Some(Duration::from_secs(300)),
        });
        init(cx);
        assert!(snapshot(cx).away_secs(Instant::now()).is_some());
        assert_eq!(snapshot(cx).idle(), Some(Duration::from_secs(300)));

        let started = Instant::now() - Duration::from_secs(30);
        let running = AwaySignal::HERE.observe(false, Some(Duration::from_secs(300)), started);
        cx.global_mut::<AppPresence>().state = running;

        init(cx);
        assert_eq!(
            snapshot(cx),
            running,
            "a second install must not restart an absence already in progress"
        );
    });
}

#[gpui::test]
fn test_samples_are_isolated_and_unseeded_apps_start_present(cx: &mut TestAppContext) {
    let other = cx.new_app();
    cx.update(|cx| {
        let started = Instant::now() - Duration::from_secs(120);
        seed_for_test(
            AwaySignal::HERE.observe(false, Some(Duration::from_secs(300)), started),
            false,
            Some(Duration::from_secs(300)),
            cx,
        );
        assert!(is_away(cx));
    });
    other.update(|cx| {
        init(cx);
        assert_eq!(snapshot(cx), AwaySignal::HERE);
        assert!(!is_away(cx));
        assert_eq!(snapshot(cx), AwaySignal::HERE);
    });
    cx.update(|cx| assert!(is_away(cx)));
}

#[gpui::test]
fn an_unavailable_test_sensor_stays_unavailable_on_install_and_observe(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(TestPresenceSample {
            app_active: false,
            idle: None,
        });
        init(cx);
        assert!(snapshot(cx).away_secs(Instant::now()).is_some());
        assert_eq!(snapshot(cx).idle(), None);

        let started = Instant::now() - Duration::from_secs(120);
        seed_for_test(
            AwaySignal::HERE.observe(false, None, started),
            false,
            None,
            cx,
        );
        assert!(is_away(cx));
        assert_eq!(snapshot(cx).idle(), None);

        cx.set_global(TestPresenceSample {
            app_active: true,
            idle: Some(Duration::ZERO),
        });
        assert!(!is_away(cx));
        assert_eq!(snapshot(cx), AwaySignal::HERE);
    });
}

/// The single-source-of-truth claim: `rule()` reads the live store rather
/// than a mirrored copy, so a non-default `[presence]` reaches the gate
/// with no sync step. The fixture fallback is asserted first so the test
/// cannot pass by both sides being the default.
#[gpui::test]
async fn the_rule_is_read_live_from_the_settings_store(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let defaults = daruda_config::PresenceConfig::default();
        assert_eq!(
            rule(cx),
            AwayRule {
                grace: Duration::from_secs(defaults.away_grace_secs),
                idle_bar: Duration::from_secs(defaults.away_idle_secs),
                foreground_idle_bar: Duration::from_secs(defaults.away_idle_foreground_secs),
            },
            "no store installed: the config defaults stand in"
        );

        let mut config = daruda_config::Config::default();
        config.presence.away_grace_secs = 3;
        config.presence.away_idle_secs = 7;
        config.presence.away_idle_foreground_secs = 11;
        assert_ne!(config.presence.away_grace_secs, defaults.away_grace_secs);
        crate::settings_store::SettingsStore::init(cx);
        cx.global_mut::<crate::settings_store::SettingsStore>()
            .set_user_for_testing(config);

        assert_eq!(
            rule(cx),
            AwayRule {
                grace: Duration::from_secs(3),
                idle_bar: Duration::from_secs(7),
                foreground_idle_bar: Duration::from_secs(11),
            }
        );
    });
}

#[gpui::test]
async fn is_away_reports_the_verdict_for_both_signals(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let started = Instant::now() - Duration::from_secs(120);
        // Blurred long enough, but the machine is still being used.
        seed_for_test(
            AwaySignal::HERE.observe(false, Some(Duration::from_secs(2)), started),
            false,
            Some(Duration::from_secs(2)),
            cx,
        );
        assert!(!is_away(cx));

        // Same absence, now with the input gone quiet.
        seed_for_test(
            AwaySignal::HERE.observe(false, Some(Duration::from_secs(300)), started),
            false,
            Some(Duration::from_secs(300)),
            cx,
        );
        assert!(is_away(cx));
    });
}

/// Coming back to any daruda window ends a tracked absence on the
/// activation edge.
#[gpui::test]
fn returning_to_a_window_clears_tracked_absence_on_the_activation_edge(cx: &mut TestAppContext) {
    crate::test_support::init_gpui_component(cx);
    cx.update(init);
    let handle = cx.add_window(|window, cx| {
        use gpui::AppContext as _;
        let blank = cx.new(|_| Blank);
        crate::ui::Root::new(blank, window, cx)
    });
    cx.run_until_parked();
    let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
    vcx.deactivate_window();
    vcx.update(|window, cx| {
        seed_for_test(
            AwaySignal::HERE.observe(
                false,
                Some(Duration::from_secs(300)),
                Instant::now() - Duration::from_secs(30),
            ),
            true,
            Some(Duration::from_secs(300)),
            cx,
        );
        window.activate_window();
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(snapshot(cx).away_secs(Instant::now()).is_none());
    });
}

struct Blank;

impl gpui::Render for Blank {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::Empty
    }
}
