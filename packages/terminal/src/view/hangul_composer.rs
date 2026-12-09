//! Client-side Hangul composer.
//!
//! macOS IME occasionally commits individual Hangul Compatibility Jamo
//! (U+3131..U+3163) to our EntityInputHandler instead of precomposed
//! syllables (e.g. during the Mach Port init delay right after an
//! input-source switch). Emitting raw compat jamo to the PTY triggers
//! a Claude Code rendering bug — Claude advances its internal column
//! by a fixed +2 per committed char regardless of display width,
//! leaving the previous cursor-block cell untouched after every
//! narrow commit and accumulating visible `█` ghosts. See
//! `Projects/daruda/Tasks/Hangul-IME-Composer-Plan.md`.
//!
//! This composer sits in front of the PTY write path and combines
//! consecutive compat jamo into precomposed syllables
//! (U+AC00..U+D7A3, East Asian Wide) before anything reaches the PTY.
//! Non-Hangul input and fully-formed syllables pass through unchanged.
//! The composer holds at most one in-progress syllable; a non-jamo
//! input, a syllable boundary (choseong-overlap), or explicit
//! [`HangulComposer::flush`] / [`HangulComposer::reset`] releases it.
//!
//! Handles LV / LVT syllables: single-consonant choseong + jungseong +
//! optional single-consonant jongseong + jong-migration when a vowel
//! follows a jong. Does not compose compound jong / compound jung /
//! cluster splits.

use super::jamo::{
    HANGUL_S_BASE, choseong_index, is_compat_choseong, is_compat_jongseong, is_compat_jungseong,
    is_hangul_compat_jamo, jongseong_index, jungseong_index,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Empty,
    /// Choseong alone — waiting for a vowel.
    Cho(char),
    /// Choseong + jungseong = LV syllable.
    ChoJung(char, char),
    /// Choseong + jungseong + jongseong = LVT syllable.
    ChoJungJong(char, char, char),
}

pub(crate) struct HangulComposer {
    state: State,
}

impl HangulComposer {
    pub(crate) fn new() -> Self {
        Self {
            state: State::Empty,
        }
    }

    /// Feed one character. Returns zero or more strings to forward to
    /// the PTY in emit order. Non-Hangul input first flushes any
    /// in-progress syllable, then passes the character through.
    pub(crate) fn feed(&mut self, ch: char) -> Vec<String> {
        if !is_hangul_compat_jamo(ch) {
            let mut out = Vec::with_capacity(2);
            if let Some(s) = self.flush() {
                out.push(s);
            }
            out.push(ch.to_string());
            return out;
        }
        self.feed_jamo(ch)
    }

    fn feed_jamo(&mut self, ch: char) -> Vec<String> {
        match self.state {
            State::Empty => {
                if is_compat_choseong(ch) {
                    self.state = State::Cho(ch);
                    Vec::new()
                } else {
                    // Jungseong or pure-cluster jongseong with no
                    // choseong in play. Cannot anchor a syllable —
                    // emit as-is so the caller is not surprised by
                    // swallowed input.
                    vec![ch.to_string()]
                }
            }
            State::Cho(c) => {
                if is_compat_jungseong(ch) {
                    self.state = State::ChoJung(c, ch);
                    Vec::new()
                } else if is_compat_choseong(ch) {
                    // Consonant after consonant without an intervening
                    // vowel: flush the first as a standalone jamo,
                    // start a fresh Cho. Rare outside of deliberate
                    // testing, but matches Korean IME intuition.
                    self.state = State::Cho(ch);
                    vec![c.to_string()]
                } else {
                    // Compat jamo that's neither a cho nor a jung
                    // (pure-cluster jongseong). Flush the cho and
                    // emit the stray jamo.
                    self.state = State::Empty;
                    vec![c.to_string(), ch.to_string()]
                }
            }
            State::ChoJung(c, v) => {
                if is_compat_jongseong(ch) {
                    self.state = State::ChoJungJong(c, v, ch);
                    Vec::new()
                } else if is_compat_jungseong(ch) {
                    // Two consecutive vowels: flush LV, then emit the
                    // new vowel as a standalone jamo (cannot start a
                    // new syllable with a vowel).
                    let lv = compose_lv(c, v);
                    self.state = State::Empty;
                    vec![lv.to_string(), ch.to_string()]
                } else if is_compat_choseong(ch) {
                    // A choseong that isn't jongseong-capable (ㄸ / ㅃ
                    // / ㅉ). Flush LV, start a new Cho.
                    let lv = compose_lv(c, v);
                    self.state = State::Cho(ch);
                    vec![lv.to_string()]
                } else {
                    // Defensive path — compat jamo that classifies
                    // as none of cho / jung / jong. Not currently
                    // reachable given the U+3131..U+3163 table, but
                    // degrade gracefully.
                    let lv = compose_lv(c, v);
                    self.state = State::Empty;
                    vec![lv.to_string(), ch.to_string()]
                }
            }
            State::ChoJungJong(c, v, t) => {
                if is_compat_jungseong(ch) {
                    // Jong-migration: a vowel after the jong means
                    // the user was starting a new syllable with the
                    // jong as its cho. Flush LV (without the jong)
                    // and transition. Only safe when the jong is a
                    // single consonant that's also a valid cho — cluster
                    // jongs are not split (ㄳ → ㄱ+ㅅ).
                    if is_compat_choseong(t) {
                        let lv = compose_lv(c, v);
                        self.state = State::ChoJung(t, ch);
                        vec![lv.to_string()]
                    } else {
                        // Cluster jong: flush the full LVT, emit the
                        // vowel as a standalone jamo.
                        let lvt = compose_lvt(c, v, t);
                        self.state = State::Empty;
                        vec![lvt.to_string(), ch.to_string()]
                    }
                } else if is_compat_choseong(ch) {
                    // New syllable's cho. Flush LVT, start fresh Cho.
                    let lvt = compose_lvt(c, v, t);
                    self.state = State::Cho(ch);
                    vec![lvt.to_string()]
                } else {
                    // Another jongseong / cluster after an LVT. Compound
                    // jongs are not composed; flush what we have and emit
                    // the input as-is.
                    let lvt = compose_lvt(c, v, t);
                    self.state = State::Empty;
                    vec![lvt.to_string(), ch.to_string()]
                }
            }
        }
    }

    /// Emit the in-progress syllable as a precomposed string and
    /// return to [`State::Empty`]. Returns `None` when nothing is in
    /// flight. Callers invoke this when a control key, special
    /// sequence, or mode change (e.g. Cmd+F search overlay) would
    /// otherwise strand the partial composition in an unrelated
    /// context.
    pub(crate) fn flush(&mut self) -> Option<String> {
        let state = std::mem::replace(&mut self.state, State::Empty);
        match state {
            State::Empty => None,
            State::Cho(c) => Some(c.to_string()),
            State::ChoJung(c, v) => Some(compose_lv(c, v).to_string()),
            State::ChoJungJong(c, v, t) => Some(compose_lvt(c, v, t).to_string()),
        }
    }

    /// Drop the in-progress syllable without emitting. Used when the
    /// host context (e.g. the search overlay takes over input
    /// routing) invalidates the PTY target and flushing would leak a
    /// partial syllable into an unrelated buffer.
    pub(crate) fn reset(&mut self) {
        self.state = State::Empty;
    }

    /// True when the composer holds a lone choseong with no jungseong
    /// yet. Callers use this to decide whether to flush on an incoming
    /// consonant preedit: a bare Cho cannot combine with another
    /// consonant, so flushing it immediately is correct; a ChoJung
    /// state may still accept a jongseong, so it must not be flushed.
    pub(crate) fn is_cho_only(&self) -> bool {
        matches!(self.state, State::Cho(_))
    }

    /// True when the composer holds any in-progress syllable.
    pub(crate) fn is_composing(&self) -> bool {
        !matches!(self.state, State::Empty)
    }

    /// Returns what the preedit should show if `ch` were the next jamo,
    /// without mutating the composer. Returns `None` when `ch` cannot
    /// extend the current state (e.g. a new choseong arriving after
    /// ChoJungJong, or a consonant arriving in Empty state).
    pub(crate) fn peek_with(&self, ch: char) -> Option<String> {
        if !is_hangul_compat_jamo(ch) {
            return None;
        }
        match self.state {
            State::Empty => None,
            State::Cho(c) if is_compat_jungseong(ch) => Some(compose_lv(c, ch).to_string()),
            State::ChoJung(c, v) if is_compat_jongseong(ch) => {
                Some(compose_lvt(c, v, ch).to_string())
            }
            _ => None,
        }
    }

    #[cfg(test)]
    fn is_idle(&self) -> bool {
        matches!(self.state, State::Empty)
    }
}

/// Compose a single LV (choseong + jungseong) syllable. Panics only on
/// an upstream classification bug — every caller routes through the
/// compat-jamo classifiers before reaching here.
fn compose_lv(cho: char, jung: char) -> char {
    let cho_i = choseong_index(cho).expect("compose_lv: cho outside choseong table");
    let jung_i = jungseong_index(jung).expect("compose_lv: jung outside jungseong table");
    char::from_u32(HANGUL_S_BASE + (cho_i * 21 + jung_i) * 28)
        .expect("LV codepoint inside Hangul syllable block")
}

/// Compose a full LVT (cho + jung + jong) syllable.
fn compose_lvt(cho: char, jung: char, jong: char) -> char {
    let cho_i = choseong_index(cho).expect("compose_lvt: cho outside choseong table");
    let jung_i = jungseong_index(jung).expect("compose_lvt: jung outside jungseong table");
    let jong_i = jongseong_index(jong).expect("compose_lvt: jong outside jongseong table");
    char::from_u32(HANGUL_S_BASE + (cho_i * 21 + jung_i) * 28 + jong_i)
        .expect("LVT codepoint inside Hangul syllable block")
}

#[cfg(test)]
mod tests;
