use super::*;

/// Every helper drives the state the way production does — through
/// [`PickerState::on_key`] — so the tests cover the path the views
/// actually take rather than the private steps behind it.
fn typed(query: &str) -> PickerState {
    let mut state = PickerState::default();
    for ch in query.chars() {
        state.on_key(&ch.to_string(), Some(ch), 0);
    }
    state
}

fn press_down(state: &mut PickerState, visible_len: usize) -> PickerKey {
    state.on_key("down", None, visible_len)
}

#[test]
fn move_down_caps_at_visible_rows() {
    let mut state = PickerState::default();
    for _ in 0..100 {
        press_down(&mut state, 3);
    }
    assert_eq!(state.focused_index(), 2);
}

#[test]
fn move_down_on_an_empty_list_stays_put() {
    let mut state = PickerState::default();
    press_down(&mut state, 0);
    assert_eq!(state.focused_index(), 0);
}

#[test]
fn move_up_stops_at_the_first_row() {
    let mut state = PickerState::default();
    state.on_key("up", None, 3);
    assert_eq!(state.focused_index(), 0);
}

/// The `PALETTE_MAX_VISIBLE` cap lives in `visible()` and nowhere
/// else. `move_down` is handed an already-capped length, so a longer
/// one must be honoured rather than clamped — a regression here would
/// silently restore the second copy of the cap.
#[test]
fn move_down_does_not_reapply_the_visible_cap() {
    let beyond_cap = theme::PALETTE_MAX_VISIBLE + 5;
    let mut state = PickerState::default();
    for _ in 0..beyond_cap {
        press_down(&mut state, beyond_cap);
    }
    assert_eq!(state.focused_index(), beyond_cap - 1);
}

#[test]
fn visible_caps_the_row_count() {
    let labels: Vec<String> = (0..theme::PALETTE_MAX_VISIBLE + 7)
        .map(|i| format!("lane-{i}"))
        .collect();
    let state = PickerState::default();
    assert_eq!(state.visible(&labels).len(), theme::PALETTE_MAX_VISIBLE);
}

/// The cap is applied to the *ranking*, not to the input. Reversing
/// the two — `fuzzy_match(query, &labels[..MAX])` — reads as a
/// harmless optimisation and passes every other test here, while
/// dropping the only match a user typed for whenever it sits past the
/// cap in the caller's order. That is the "the palette can't find my
/// command" report.
#[test]
fn the_cap_is_applied_after_the_ranking() {
    let last = theme::PALETTE_MAX_VISIBLE + 4;
    let mut labels: Vec<String> = (0..last).map(|i| format!("filler-{i}")).collect();
    labels.push("unique-target".to_string());
    let state = typed("target");
    assert_eq!(state.visible(&labels), vec![last]);
}

#[test]
fn input_resets_the_selection() {
    let mut state = PickerState::default();
    state.focus(4);
    state.on_key("a", Some('a'), 5);
    assert_eq!(state.focused_index(), 0);

    state.focus(4);
    state.on_key("backspace", None, 5);
    assert_eq!(state.focused_index(), 0);
    assert_eq!(state.query(), "");
}

#[test]
fn reset_clears_both_the_query_and_the_selection() {
    let mut state = typed("feat");
    state.focus(3);
    state.reset();
    assert_eq!(state.query(), "");
    assert_eq!(state.focused_index(), 0);
}

/// An index left dangling by a candidate swap is kept, not clamped;
/// the safety net is that it reads back as `None` so Enter no-ops.
#[test]
fn an_out_of_range_focus_is_kept_and_reads_as_none() {
    let labels = ["daruda / main", "daruda / feat"];
    let mut state = PickerState::default();
    state.focus(9);
    assert_eq!(state.focused_index(), 9);
    assert!(state.visible(&labels).get(state.focused_index()).is_none());
}

#[test]
fn on_key_maps_escape_and_enter_to_intents() {
    let mut state = PickerState::default();
    assert_eq!(state.on_key("escape", None, 3), PickerKey::Dismiss);
    assert_eq!(state.on_key("enter", None, 3), PickerKey::Confirm);
    // Neither touches the picker's own state.
    assert_eq!(state.query(), "");
    assert_eq!(state.focused_index(), 0);
}

/// The two overlay keys come from the shared mapping, so a picker
/// with no list answers them identically to one with a list.
#[test]
fn overlay_key_owns_escape_and_enter_and_nothing_else() {
    assert_eq!(overlay_key("escape"), Some(PickerKey::Dismiss));
    assert_eq!(overlay_key("enter"), Some(PickerKey::Confirm));
    for key in ["up", "down", "backspace", "x", ""] {
        assert_eq!(overlay_key(key), None, "{key}");
    }
}

#[test]
fn on_key_navigates_and_edits_in_place() {
    let mut state = typed("ab");
    assert_eq!(state.on_key("down", None, 3), PickerKey::Changed);
    assert_eq!(state.focused_index(), 1);
    assert_eq!(state.on_key("up", None, 3), PickerKey::Changed);
    assert_eq!(state.focused_index(), 0);
    assert_eq!(state.on_key("backspace", None, 3), PickerKey::Changed);
    assert_eq!(state.query(), "a");
}

#[test]
fn on_key_appends_printable_ascii() {
    let mut state = PickerState::default();
    assert_eq!(state.on_key("x", Some('x'), 3), PickerKey::Changed);
    assert_eq!(state.on_key("space", Some(' '), 3), PickerKey::Changed);
    assert_eq!(state.on_key("slash", Some('/'), 3), PickerKey::Changed);
    assert_eq!(state.query(), "x /");
}

/// Pins today's behaviour on purpose: a non-ASCII character is
/// dropped, so a Korean user cannot type Hangul into a picker even
/// though the labels are localized (`locales/ko.yml` has
/// `"레인 전환…"`). Not fixable here — the query is a key-down
/// accumulator, and AGENTS.md pitfall #4 forbids routing IME text
/// through `on_key_down`. The real fix is adopting
/// `crate::ui::input` / `InputState`, as `command/history.rs`
/// already does.
#[test]
fn on_key_ignores_non_ascii_input() {
    let mut state = PickerState::default();
    assert_eq!(state.on_key("한", Some('한'), 3), PickerKey::Unchanged);
    assert_eq!(state.query(), "");
}
