use super::*;

/// Drive the composer with a sequence of input chars, collecting
/// every emission plus the final `flush()` result. Models how callers
/// drive replacement text through the composer.
fn drive(input: &str) -> Vec<String> {
    let mut c = HangulComposer::new();
    let mut out: Vec<String> = Vec::new();
    for ch in input.chars() {
        out.extend(c.feed(ch));
    }
    if let Some(s) = c.flush() {
        out.push(s);
    }
    out
}

#[test]
fn drive_emits_composed_syllables_and_passthrough() {
    for (input, expected) in [
        // ㅇ(U+3147) + ㅏ(U+314F) + ㄴ(U+3134) → "안" (U+C548)
        ("ㅇㅏㄴ", &["안"][..]),
        // ㄱ a → standalone ㄱ then a
        ("ㄱa", &["ㄱ", "a"][..]),
        // 가(ㄱㅏ) then ASCII 'x' → "가", "x"
        ("ㄱㅏx", &["가", "x"][..]),
        // ㅇㅏㄴㅏ → 안 in flight, next ㅏ migrates ㄴ to new syllable:
        // flush "아" (LV without jong) + in-flight "나" (ChoJung) that
        // flush() releases at the end. Matches Korean IME behaviour.
        ("ㅇㅏㄴㅏ", &["아", "나"][..]),
        // ㄱㄴ → ㄱ then in-flight ㄴ (Cho state) flushed at end.
        ("ㄱㄴ", &["ㄱ", "ㄴ"][..]),
        // abc → emitted 1:1 with no state change.
        ("abc", &["a", "b", "c"][..]),
        // ASCII around a composed syllable — each boundary forces a
        // flush, keeping emit order stable.
        ("aㅇㅏㄴb", &["a", "안", "b"][..]),
        // A fully-formed syllable from macOS IME (not a compat jamo)
        // must pass through unchanged — the composer is jamo-only.
        ("안", &["안"][..]),
        // ㅇㅏㄴㄴㅕㅇ → 안 + 녕. The ㄴ between syllables migrates
        // from the first syllable's jong to the second's cho when ㅕ
        // arrives.
        ("ㅇㅏㄴㄴㅕㅇ", &["안", "녕"][..]),
        // ㄱㅏㅏ: first ㅏ closes the LV to 가; second ㅏ cannot start
        // a new syllable, so it falls through as a standalone jamo.
        ("ㄱㅏㅏ", &["가", "ㅏ"][..]),
        // ㄱ + ㄳ (pure-cluster jongseong, not a choseong): flush ㄱ
        // and pass the cluster through as a standalone jamo.
        // ㄳ = U+3133
        ("ㄱㄳ", &["ㄱ", "ㄳ"][..]),
        // 안 in flight, ㅁ starts a new syllable (it's a choseong,
        // not a jung/jong add) → flush 안, start Cho(ㅁ).
        ("ㅇㅏㄴㅁ", &["안", "ㅁ"][..]),
        // Empty + jung → no syllable to anchor, emit the jamo.
        ("ㅏ", &["ㅏ"][..]),
    ] {
        assert_eq!(drive(input), expected, "{input}");
    }
}

#[test]
fn reset_during_composition_drops_buffer() {
    // Reset drops partial composition without emitting. Protects
    // against leaking a syllable into an unrelated PTY when e.g. the
    // search overlay takes focus.
    let mut c = HangulComposer::new();
    c.feed('ㄱ');
    c.feed('ㅏ');
    c.reset();
    assert!(c.is_idle());
    assert!(c.flush().is_none());
}

#[test]
fn flush_on_empty_returns_none() {
    let mut c = HangulComposer::new();
    assert!(c.flush().is_none());
    assert!(c.is_idle());
}

#[test]
fn flush_on_cho_returns_lone_jamo() {
    let mut c = HangulComposer::new();
    c.feed('ㄱ');
    assert_eq!(c.flush(), Some("ㄱ".into()));
}

#[test]
fn flush_on_lv_returns_syllable() {
    let mut c = HangulComposer::new();
    c.feed('ㄱ');
    c.feed('ㅏ');
    assert_eq!(c.flush(), Some("가".into()));
}

#[test]
fn flush_on_lvt_returns_full_syllable() {
    let mut c = HangulComposer::new();
    c.feed('ㅎ');
    c.feed('ㅏ');
    c.feed('ㄴ');
    assert_eq!(c.flush(), Some("한".into()));
}

#[test]
fn lvt_with_cluster_jong_flushes_on_vowel() {
    // Manually seed a ChoJungJong where the jong is a cluster
    // (ㄳ is jong-valid but not a choseong). A following vowel
    // must NOT migrate a cluster onto the next syllable —
    // flush full LVT and emit the vowel standalone.
    let mut c = HangulComposer::new();
    c.feed('ㄱ');
    c.feed('ㅏ');
    // ㄳ (cluster jong, not a choseong)
    c.feed('ㄳ');
    let out = c.feed('ㅏ');
    // ㄱ + ㅏ + ㄳ = U+AC03 "갃"; the trailing vowel cannot migrate a
    // cluster jong onto a new syllable, so the full LVT flushes and
    // ㅏ lands as a standalone jamo.
    assert_eq!(out, vec!["갃", "ㅏ"]);
    assert!(c.flush().is_none());
}

#[test]
fn no_emit_while_composing() {
    // While a syllable is still being assembled, feed returns
    // nothing. This is the property Claude relies on — no commit
    // byte reaches the PTY until the composer releases the final
    // (wide) syllable.
    let mut c = HangulComposer::new();
    assert!(c.feed('ㄱ').is_empty());
    assert!(c.feed('ㅏ').is_empty());
    assert!(c.feed('ㅇ').is_empty()); // jong add
    // Nothing has been emitted yet; three compat jamo in, zero
    // out, one wide syllable pending.
    assert_eq!(c.flush(), Some("강".into()));
}

#[test]
fn feed_never_emits_del_or_bs() {
    // Invariant the composer exists to preserve: no output
    // string ever contains DEL (0x7f) or BS (0x08). The retired
    // DEL + rewrite recomposition path would have leaked these
    // into Claude Code's input stream on every composed syllable.
    // Exhaustively exercise the choseong × jungseong × optional
    // jongseong space so a future edit that reintroduces a
    // "send DEL before rewriting" shortcut is caught here.
    let choseong: [char; 19] = [
        'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ',
        'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
    ];
    let jungseong: [char; 21] = [
        'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ',
        'ㅞ', 'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
    ];
    let jongseong_single: [char; 19] = [
        'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ',
        'ㅎ', 'ㄳ', 'ㄵ', 'ㅄ',
    ];

    let check = |s: &str| {
        assert!(
            !s.as_bytes().contains(&0x7f) && !s.as_bytes().contains(&0x08),
            "composer emitted DEL/BS byte in {s:?}"
        );
    };

    for &cho in &choseong {
        for &jung in &jungseong {
            for &jong in &jongseong_single {
                let out = drive(&format!("{cho}{jung}{jong}"));
                for s in out {
                    check(&s);
                }
            }
        }
    }

    // Mixed sequences that exercise the jong-migration and
    // non-jamo-boundary paths — the most likely regression sites.
    for seq in [
        "ㅇㅏㄴㄴㅕㅇㅎㅏㅅㅔㅇㅛ", // 안녕하세요
        "ㄱㅏaㄴㅏb",
        "ㅎㅎㅎ",
        "ㅏㅣㅗ",
        "ㅇㅏㄴㅏ", // jong migration
        "ㅎㅏㄴㄱㅏ",
    ] {
        for s in drive(seq) {
            check(&s);
        }
    }
}
