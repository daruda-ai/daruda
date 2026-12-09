//! The one place that decides whether the user is away from daruda.
//!
//! App-wide rather than per-`Workspace`: absence is one shared truth, while
//! the pump that samples it runs once per open window
//! (`WindowRegistry::for_each_workspace`).
//!
//! Owns the *judgement* only. A delivery channel calls [`is_away`] for a
//! `bool`; the thresholds and the two OS queries never reach its signature.

use std::time::{Duration, Instant};

use gpui::{App, Global, Window};

#[cfg(not(test))]
use crate::platform::attention::{is_app_active, system_idle_seconds};
use crate::platform::presence::{AwayRule, AwaySignal};

pub(crate) struct AppPresence {
    state: AwaySignal,
}

impl Global for AppPresence {}

/// Install the tracker, seeded from the live signals. Idempotent (the
/// `globals.rs` convention) so a second call cannot reset an absence already
/// in progress.
pub(crate) fn init(cx: &mut App) {
    if cx.has_global::<AppPresence>() {
        return;
    }
    let (active, idle) = sample(cx);
    let state = AwaySignal::HERE.observe(active, idle, Instant::now());
    cx.set_global(AppPresence { state });
    track_new_windows::<crate::ui::Root>(cx);
}

/// Root wraps every window daruda opens — workspace and settings alike.
/// Register at app startup so auxiliary windows participate without a Workspace.
fn track_new_windows<T: 'static>(cx: &App) {
    cx.observe_new::<T>(|_, window, cx| {
        if let Some(window) = window {
            cx.observe_window_activation(window, |_, window, cx| {
                observe_window_activation(window, cx);
            })
            .detach();
        }
    })
    .detach();
}

fn observe_window_activation(window: &Window, cx: &mut App) {
    observe(cx);
    crate::remote_channel::trace::state("window.activation", || {
        let state = snapshot(cx);
        let away_secs = state.away_secs(Instant::now());
        format!(
            "pid={} window_id={:?} window_active={} app_active={} away_secs={} idle_secs={}",
            std::process::id(),
            window.window_handle().window_id(),
            window.is_window_active(),
            away_secs.is_none(),
            crate::remote_channel::trace::opt(away_secs),
            crate::remote_channel::trace::opt(state.idle().map(|i| i.as_secs())),
        )
    });
}

/// Fold both absence signals in. Called on every window-activation edge, on
/// the periodic pump, and by [`is_away`] itself. A missing global is a no-op,
/// for fixtures without the app startup sequence.
///
/// The pump's call is load-bearing: absence is stamped only on an edge this
/// function observes, so an edge missed between pings would be stamped at ping
/// time with `away_secs = 0` and read as present. With no queue behind the
/// gate that ping is then dropped for good, not merely delayed — the pump
/// bounds the mis-dating to one tick.
pub(crate) fn observe(cx: &mut App) {
    if !cx.has_global::<AppPresence>() {
        return;
    }
    let (active, idle) = sample(cx);
    let now = Instant::now();
    let presence = cx.global_mut::<AppPresence>();
    presence.state = presence.state.observe(active, idle, now);
}

/// Whether the user is away right now.
///
/// Samples both signals first, so the answer is never a stale reading from
/// the last pump tick — the caller asks at the instant it must decide, and
/// gets an answer measured at that instant.
pub(crate) fn is_away(cx: &mut App) -> bool {
    observe(cx);
    snapshot(cx).is_away(rule(cx), Instant::now())
}

/// The tracked signal. Falls back to `HERE` when the global is absent, which
/// is the safe direction: present means a ping is dropped rather than sent to
/// a phone that may not want it.
pub(crate) fn snapshot(cx: &App) -> AwaySignal {
    cx.try_global::<AppPresence>()
        .map_or(AwaySignal::HERE, |presence| presence.state)
}

/// The user's definition of absence. Read live rather than mirrored onto a
/// field: one source, no sync path to keep in step, and `[presence]` picks up
/// live config reload for free. The missing-store fallback is for test
/// fixtures — every production caller reaches this through a live `Workspace`,
/// long after `SettingsStore::init`.
pub(crate) fn rule(cx: &App) -> AwayRule {
    let cfg = cx
        .try_global::<crate::settings_store::SettingsStore>()
        .map_or_else(daruda_config::PresenceConfig::default, |store| {
            store.user().presence.clone()
        });
    AwayRule {
        grace: Duration::from_secs(cfg.away_grace_secs),
        idle_bar: Duration::from_secs(cfg.away_idle_secs),
        foreground_idle_bar: Duration::from_secs(cfg.away_idle_foreground_secs),
    }
}

/// A negative idle reading is clamped to zero; an unavailable sensor stays `None`.
#[cfg(not(test))]
fn sample(_cx: &App) -> (bool, Option<Duration>) {
    let active = is_app_active();
    let idle = system_idle_seconds().map(|secs| Duration::from_secs_f64(secs.max(0.0)));
    (active, idle)
}

/// Test apps never query the host: concurrent HID queries can block in macOS.
/// An unseeded fixture starts present; overrides belong to that App alone.
#[cfg(test)]
fn sample(cx: &App) -> (bool, Option<Duration>) {
    cx.try_global::<TestPresenceSample>()
        .map_or((true, Some(Duration::ZERO)), |sample| {
            (sample.app_active, sample.idle)
        })
}

#[cfg(test)]
struct TestPresenceSample {
    app_active: bool,
    idle: Option<Duration>,
}

#[cfg(test)]
impl Global for TestPresenceSample {}

#[cfg(test)]
pub(crate) fn seed_for_test(
    state: AwaySignal,
    app_active: bool,
    idle: Option<Duration>,
    cx: &mut App,
) {
    cx.set_global(TestPresenceSample { app_active, idle });
    init(cx);
    cx.global_mut::<AppPresence>().state = state;
}

#[cfg(test)]
mod tests;
