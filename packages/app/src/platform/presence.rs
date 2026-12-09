//! What "the user is away from daruda" means, and nothing else.
//!
//! [`super::attention::is_app_active`] is one sample; the private `Presence`
//! is how long that sample has held, so a gate need not fire on a blink.
//! Foreground state alone still cannot tell "left the machine" from "working
//! in another app", so [`AwaySignal`] folds in input idleness and answers the
//! one question callers have — [`AwaySignal::is_away`]. `Presence` stays
//! module-private so half the evidence is not reachable on its own.
//!
//! Pure and testable without a live `NSApplication` or HID query.

use std::time::{Duration, Instant};

/// App presence, with absence carrying its own start time.
///
/// A bare `bool` reads `false` both when the user left and when the window
/// blinked. Pairing it with an `Option<Instant>` meaningful only while
/// absent would leave the invalid combination representable, so the
/// timestamp lives inside the absent variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    /// daruda is the foreground app.
    Here,
    /// daruda has not been foreground since `since`.
    Away { since: Instant },
}

impl Presence {
    /// Fold one observation in. `since` is stamped only on the
    /// `Here -> Away` edge — an absence that keeps being observed must not
    /// restart its own clock, or a grace window never fills.
    fn observe(self, app_active: bool, now: Instant) -> Self {
        match (self, app_active) {
            (_, true) => Self::Here,
            (Self::Here, false) => Self::Away { since: now },
            (away @ Self::Away { .. }, false) => away,
        }
    }

    /// A foreground sample never counts as absence, even with zero grace.
    fn away_for_at_least(self, grace: Duration, now: Instant) -> bool {
        match self {
            Self::Here => false,
            Self::Away { since } => now.saturating_duration_since(since) >= grace,
        }
    }

    /// Seconds of unbroken absence, or `None` while present.
    fn away_secs(self, now: Instant) -> Option<f64> {
        match self {
            Self::Here => None,
            Self::Away { since } => Some(now.saturating_duration_since(since).as_secs_f64()),
        }
    }
}

/// What absence means. Idleness decides; the foreground signal only chooses
/// *which* idle bar applies. See `daruda_config::PresenceConfig` for why
/// requiring the blur outright is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AwayRule {
    /// How long daruda must stay out of the foreground before the lower bar
    /// applies. Absorbs a focus blink, including one no human caused —
    /// another process taking the foreground raises the same edge a
    /// deliberate app switch does.
    pub grace: Duration,
    /// Idle bar once that blur is sustained: the user is demonstrably in some
    /// other window, so silence needs less corroboration.
    pub idle_bar: Duration,
    /// Idle bar while daruda is still frontmost, where silence is as likely
    /// to be reading as leaving. Never below [`Self::idle_bar`] — see
    /// `PresenceConfig::clamp`.
    pub foreground_idle_bar: Duration,
}

/// Both absence signals, folded. Holding them in one value is what keeps
/// [`Self::is_away`] a question with no arguments beyond the rule and the
/// clock — a caller cannot accidentally answer it from half the evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AwaySignal {
    blur: Presence,
    /// `None` when the platform cannot report input idleness (see
    /// [`super::attention::system_idle_seconds`]).
    idle: Option<Duration>,
}

impl AwaySignal {
    /// Foreground, with no idleness accrued.
    pub const HERE: Self = Self {
        blur: Presence::Here,
        idle: Some(Duration::ZERO),
    };

    /// Fold one observation of both signals in. Idleness is a level the OS
    /// reports outright, so it replaces rather than accumulates; only the
    /// blur half carries state across observations.
    pub fn observe(self, app_active: bool, idle: Option<Duration>, now: Instant) -> Self {
        Self {
            blur: self.blur.observe(app_active, now),
            idle,
        }
    }

    /// Whether the user is away right now: input has been silent for at least
    /// the bar that the foreground state selects.
    ///
    /// A host that cannot report idleness falls back to the blur alone rather
    /// than failing the idle test forever, which would silence every
    /// presence-gated channel on that machine.
    pub fn is_away(self, rule: AwayRule, now: Instant) -> bool {
        let blurred = self.blur.away_for_at_least(rule.grace, now);
        let Some(idle) = self.idle else {
            return blurred;
        };
        idle >= if blurred {
            rule.idle_bar
        } else {
            rule.foreground_idle_bar
        }
    }

    /// Seconds of unbroken absence from the foreground, or `None` while
    /// present. For tracing — it is one half of the verdict, not the verdict.
    pub fn away_secs(self, now: Instant) -> Option<f64> {
        self.blur.away_secs(now)
    }

    /// The last observed input idleness, or `None` if the host cannot report
    /// it. For tracing.
    pub fn idle(self) -> Option<Duration> {
        self.idle
    }
}

#[cfg(test)]
mod tests;
