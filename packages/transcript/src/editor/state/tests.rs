use super::*;
use crate::fold_mode::{BlockRule, FoldBlock};

fn matrix() -> FoldMode {
    FoldPreset::Summary.mode().with_rule(
        TurnPosition::Past,
        FoldBlock::Thinking,
        BlockRule::Collapsed,
    )
}

/// Editing into a matrix, then picking a preset, leaves `Custom` pointing
/// at the edit — that is what makes the segment a way back.
#[test]
fn a_hand_edit_survives_picking_a_preset() {
    let mut state = FoldEditorState::default();
    state.remember(FoldPreset::Auto.mode(), matrix());
    assert_eq!(state.custom(), Some(matrix()));
    state.remember(matrix(), FoldPreset::Expanded.mode());
    assert_eq!(state.custom(), Some(matrix()), "still the way back");
}

/// Two presets in a row have no edit between them to remember.
#[test]
fn preset_to_preset_remembers_nothing() {
    let mut state = FoldEditorState::default();
    state.remember(FoldPreset::Auto.mode(), FoldPreset::Summary.mode());
    assert_eq!(state.custom(), None);
}

/// The recall tracks the *latest* edit, so pressing the already-selected
/// `Custom` segment re-applies what is on screen rather than an older one.
#[test]
fn a_second_edit_replaces_the_recall() {
    let mut state = FoldEditorState::default();
    state.remember(FoldPreset::Auto.mode(), matrix());
    let later = matrix().with_rule(TurnPosition::Last, FoldBlock::Diff, BlockRule::Expanded);
    state.remember(matrix(), later);
    assert_eq!(state.custom(), Some(later));
}

/// A reset whose target is itself a matrix must not make the target the
/// recall — that is where the axis just went.
#[test]
fn a_reset_never_remembers_its_own_target() {
    let mut state = FoldEditorState::default();
    state.remember_before_reset(matrix(), matrix());
    assert_eq!(state.custom(), None, "landing where it already was");

    let other = FoldPreset::Summary.mode().with_rule(
        TurnPosition::Last,
        FoldBlock::Diff,
        BlockRule::Expanded,
    );
    state.remember_before_reset(matrix(), other);
    assert_eq!(state.custom(), Some(matrix()), "the edit, not the target");
}

/// Resetting away from a preset has no edit to keep.
#[test]
fn a_reset_from_a_preset_remembers_nothing() {
    let mut state = FoldEditorState::default();
    state.remember_before_reset(FoldPreset::Expanded.mode(), FoldPreset::Auto.mode());
    assert_eq!(state.custom(), None);
}

#[test]
fn a_segment_keeps_the_history_flag_it_finds() {
    let mut state = FoldEditorState::default();
    state.remember(FoldPreset::Auto.mode(), matrix());
    let current = FoldPreset::Auto.mode().with_collapse_history(true);
    for preset in FoldPreset::ALL {
        assert_eq!(
            state.segment_target(Some(preset), current),
            Some(preset.mode().with_collapse_history(true))
        );
    }
    assert_eq!(
        state.segment_target(None, current),
        Some(matrix().with_collapse_history(true))
    );
}

#[test]
fn every_filter_section_starts_open_and_toggles_alone() {
    let mut state = FilterEditorState::default();
    for axis in FilterAxis::ALL {
        assert!(state.is_open(axis), "{axis:?}");
    }
    state.toggle(FilterAxis::Tool);
    assert!(!state.is_open(FilterAxis::Tool));
    assert!(state.is_open(FilterAxis::Reply), "the other section stays");
    state.toggle(FilterAxis::Tool);
    assert!(state.is_open(FilterAxis::Tool));
}

#[test]
fn every_axis_has_its_own_slot() {
    let mut slots: Vec<_> = FilterAxis::ALL.into_iter().map(axis_slot).collect();
    slots.sort_unstable();
    slots.dedup();
    assert_eq!(slots.len(), FilterAxis::ALL.len());
}

#[test]
fn each_section_opens_its_own_tool_categories() {
    let mut state = FoldEditorState::default();
    state.toggle_tools(TurnPosition::Past);
    assert!(state.tools_open(TurnPosition::Past));
    assert!(
        !state.tools_open(TurnPosition::Last),
        "the other section stays shut"
    );
    state.toggle_tools(TurnPosition::Past);
    assert!(!state.tools_open(TurnPosition::Past));
}

#[test]
fn a_preset_segment_targets_its_own_matrix_and_custom_targets_the_edit() {
    let mut state = FoldEditorState::default();
    let current = FoldMode::default();
    for preset in FoldPreset::ALL {
        assert_eq!(
            state.segment_target(Some(preset), current),
            Some(preset.mode())
        );
    }
    assert_eq!(
        state.segment_target(None, current),
        None,
        "nothing edited yet"
    );
    state.remember(FoldPreset::Auto.mode(), matrix());
    assert_eq!(state.segment_target(None, current), Some(matrix()));
}
