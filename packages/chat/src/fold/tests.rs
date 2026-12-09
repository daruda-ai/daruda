use super::*;

#[test]
fn a_prompt_folds_once_its_turn_settles_and_the_user_has_the_last_word() {
    let mut state = FoldState::default();
    let ctx = FoldContext::last(false);
    let prompt = FoldKey::UserPrompt(4);
    assert!(state.is_expanded(&prompt, ctx), "open while its turn runs");

    state.settle_prompts_through(4);
    assert!(!state.is_expanded(&prompt, ctx), "folded once it settled");
    assert!(
        state.is_expanded(&FoldKey::UserPrompt(6), ctx),
        "a later prompt is not settled by an earlier turn"
    );

    state.settle_prompts_through(2);
    assert!(!state.is_expanded(&prompt, ctx), "a settle never reopens");

    state.toggle(prompt.clone(), ctx);
    assert!(state.is_expanded(&prompt, ctx), "the user's reveal wins");

    state.clear_overrides();
    assert!(
        state.is_expanded(&prompt, ctx),
        "a dropped conversation forgets"
    );
}

#[test]
fn assistant_is_always_expanded_by_default() {
    let state = FoldState::default();
    assert!(state.is_expanded(&FoldKey::Assistant(0), FoldContext::past(true)));
    assert!(state.is_expanded(&FoldKey::Assistant(0), FoldContext::past(false)));
}

#[test]
fn thinking_tracks_active_by_default() {
    let state = FoldState::default();
    assert!(state.is_expanded(&FoldKey::Thinking(0), FoldContext::past(true)));
    assert!(!state.is_expanded(&FoldKey::Thinking(0), FoldContext::past(false)));
}

#[test]
fn a_running_tool_stays_collapsed_by_default() {
    let state = FoldState::default();
    let key = FoldKey::Tool("call-1".into());
    for ctx in [
        FoldContext::past(true),
        FoldContext::past(false),
        FoldContext::last(true),
        FoldContext::last(false),
    ] {
        assert!(!state.is_expanded(&key, ctx), "{ctx:?}");
    }
}

#[test]
fn a_tool_rule_opens_the_card_whether_or_not_it_runs() {
    let key = FoldKey::Tool("t".into());
    let state = FoldState::with_mode(FoldMode::from_tokens(["auto", "last.tool=expanded"]));
    assert!(state.is_expanded(&key, FoldContext::last(true)));
    assert!(state.is_expanded(&key, FoldContext::last(false)));
    // The rule names the newest turn only; a past card keeps the default.
    assert!(!state.is_expanded(&key, FoldContext::past(true)));
}

#[test]
fn a_group_tracks_active_by_default() {
    let state = FoldState::default();
    // Both group kinds share the `running` base rule, so both are
    // asserted rather than one standing in for the other.
    for key in [FoldKey::ToolGroup("t".into()), FoldKey::ThinkingGroup(5)] {
        assert!(state.is_expanded(&key, FoldContext::past(true)), "{key:?}");
        assert!(
            !state.is_expanded(&key, FoldContext::past(false)),
            "{key:?}"
        );
    }
}

#[test]
fn tail_keeps_the_covered_steps_folded_even_while_active() {
    let state = FoldState::default();
    assert!(!state.is_expanded(&FoldKey::Tail(0), FoldContext::past(true)));
    assert!(!state.is_expanded(&FoldKey::Tail(0), FoldContext::past(false)));
}

#[test]
fn the_filter_keeps_what_it_hides_folded_even_while_active() {
    let state = FoldState::default();
    assert!(!state.is_expanded(&FoldKey::Filtered(0), FoldContext::past(true)));
    assert!(!state.is_expanded(&FoldKey::Filtered(0), FoldContext::past(false)));
}

#[test]
fn diff_is_expanded_by_default() {
    let state = FoldState::default();
    assert!(state.is_expanded(&FoldKey::Diff("call-1#0".into()), FoldContext::past(true)));
    assert!(state.is_expanded(&FoldKey::Diff("call-1#0".into()), FoldContext::past(false)));
}

#[test]
fn tool_raw_input_is_collapsed_by_default() {
    let state = FoldState::default();
    assert!(!state.is_expanded(
        &FoldKey::ToolRawInput("call-1".into()),
        FoldContext::past(true)
    ));
    assert!(!state.is_expanded(
        &FoldKey::ToolRawInput("call-1".into()),
        FoldContext::past(false)
    ));
}

#[test]
fn subagent_is_collapsed_by_default_even_while_active() {
    let state = FoldState::default();
    let key = FoldKey::Subagent("task-1".into());
    assert!(!state.is_expanded(&key, FoldContext::past(true)));
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
}

#[test]
fn subagent_override_expands_and_sticks_across_active() {
    let mut state = FoldState::default();
    let key = FoldKey::Subagent("task-1".into());
    state.toggle(key.clone(), FoldContext::past(false));
    assert!(state.is_expanded(&key, FoldContext::past(false)));
    assert!(state.is_expanded(&key, FoldContext::past(true)));
}

#[test]
fn user_override_persists_across_active_changes() {
    let mut state = FoldState::default();
    let key = FoldKey::Thinking(0);
    state.toggle(key.clone(), FoldContext::past(true));
    assert!(!state.is_expanded(&key, FoldContext::past(true)));
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
}

#[test]
fn toggle_never_touched_raw_input_flips_to_expanded_then_back() {
    let mut state = FoldState::default();
    let key = FoldKey::ToolRawInput("call-1".into());
    state.toggle(key.clone(), FoldContext::past(false));
    assert!(state.is_expanded(&key, FoldContext::past(false)));
    state.toggle(key.clone(), FoldContext::past(false));
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
}

#[test]
fn toggle_never_touched_assistant_flips_to_collapsed() {
    let mut state = FoldState::default();
    let key = FoldKey::Assistant(0);
    state.toggle(key.clone(), FoldContext::past(false));
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
}

#[test]
fn toggle_respects_active_for_effective_default() {
    let mut state = FoldState::default();
    let key = FoldKey::Thinking(1);
    state.toggle(key.clone(), FoldContext::past(true));
    assert!(!state.is_expanded(&key, FoldContext::past(true)));

    let mut state2 = FoldState::default();
    let key2 = FoldKey::Thinking(2);
    state2.toggle(key2.clone(), FoldContext::past(false));
    assert!(state2.is_expanded(&key2, FoldContext::past(false)));
}

#[test]
fn set_all_affects_only_given_keys() {
    let mut state = FoldState::default();
    let touched = FoldKey::ToolRawInput("call-1".into());
    let untouched = FoldKey::ToolRawInput("call-2".into());
    state.set_all([touched.clone()], true);

    assert!(state.is_expanded(&touched, FoldContext::past(false)));
    assert!(!state.is_expanded(&untouched, FoldContext::past(false)));
}

use daruda_transcript::fold_mode::FoldPreset;

fn every_key() -> Vec<FoldKey> {
    vec![
        FoldKey::Assistant(0),
        FoldKey::Thinking(1),
        FoldKey::Tool("t".into()),
        FoldKey::Diff("t#0".into()),
        FoldKey::ToolRawInput("t".into()),
        FoldKey::Subagent("s".into()),
        FoldKey::ToolGroup("t".into()),
        FoldKey::ThinkingGroup(5),
        FoldKey::Response(3),
        FoldKey::Tail(4),
        FoldKey::Filtered(4),
    ]
}

#[test]
fn auto_is_the_default_and_only_pins_the_newest_response() {
    let state = FoldState::default();
    let summary = FoldState::with_mode(FoldPreset::Summary.mode());
    for key in every_key() {
        for active in [true, false] {
            let base = summary.is_expanded(&key, FoldContext::past(active));
            assert_eq!(
                state.is_expanded(&key, FoldContext::past(active)),
                base,
                "past {key:?} active={active}"
            );
            let expected_last = matches!(key, FoldKey::Response(_)) || base;
            assert_eq!(
                state.is_expanded(&key, FoldContext::last(active)),
                expected_last,
                "last {key:?} active={active}"
            );
        }
    }
}

#[test]
fn summary_treats_the_newest_turn_like_history() {
    let state = FoldState::with_mode(FoldPreset::Summary.mode());
    let key = FoldKey::Response(3);
    assert!(!state.is_expanded(&key, FoldContext::last(false)));
    assert!(state.is_expanded(&key, FoldContext::last(true)));
    for key in every_key() {
        for active in [true, false] {
            assert_eq!(
                state.is_expanded(&key, FoldContext::last(active)),
                state.is_expanded(&key, FoldContext::past(active)),
                "{key:?} active={active}"
            );
        }
    }
}

/// What `summary` states for each block, read through the fold itself.
#[test]
fn summary_folds_each_block_by_its_base_rule() {
    let state = FoldState::with_mode(FoldPreset::Summary.mode());
    for (key, settled, running) in [
        (FoldKey::Assistant(0), true, true),
        (FoldKey::Diff("t#0".into()), true, true),
        (FoldKey::Thinking(1), false, true),
        (FoldKey::ThinkingGroup(5), false, true),
        (FoldKey::ToolGroup("t".into()), false, true),
        (FoldKey::Response(3), false, true),
        (FoldKey::Tool("t".into()), false, false),
        (FoldKey::Subagent("s".into()), false, false),
        (FoldKey::ToolRawInput("t".into()), false, false),
        (FoldKey::Tail(4), false, false),
        (FoldKey::Filtered(4), false, false),
    ] {
        assert_eq!(
            state.is_expanded(&key, FoldContext::past(false)),
            settled,
            "{key:?}"
        );
        assert_eq!(
            state.is_expanded(&key, FoldContext::past(true)),
            running,
            "{key:?}"
        );
    }
}

/// `running` is offered for every block, a tool card's included.
#[test]
fn a_while_running_rule_opens_any_block_only_while_it_runs() {
    for block in FoldBlock::ALL {
        let mode = FoldPreset::Summary.mode().with_rule(
            TurnPosition::Last,
            block,
            BlockRule::WhileRunning,
        );
        let state = FoldState::with_mode(mode);
        let key = every_key()
            .into_iter()
            .find(|key| key.block() == Some(block))
            .expect("every block has a key");
        assert!(
            state.is_expanded(&key, FoldContext::last(true)),
            "{block:?}"
        );
        assert!(
            !state.is_expanded(&key, FoldContext::last(false)),
            "{block:?}"
        );
    }
}

#[test]
fn expanded_opens_past_responses_and_the_newest_settled_groups() {
    let state = FoldState::with_mode(FoldPreset::Expanded.mode());
    assert!(state.is_expanded(&FoldKey::Response(0), FoldContext::past(false)));
    for key in [FoldKey::ToolGroup("t".into()), FoldKey::ThinkingGroup(2)] {
        assert!(state.is_expanded(&key, FoldContext::last(false)), "{key:?}");
        assert!(
            !state.is_expanded(&key, FoldContext::past(false)),
            "{key:?}"
        );
    }
}

#[test]
fn reseeding_moves_an_unchosen_mode_only() {
    let mut state = FoldState::with_mode(FoldPreset::Auto.mode());
    state.reseed_mode(FoldPreset::Summary.mode());
    assert_eq!(state.mode(), FoldPreset::Summary.mode());
    assert_eq!(state.chosen_mode(), None, "a reseed is not a choice");

    state.set_mode(FoldPreset::Auto.mode());
    state.reseed_mode(FoldPreset::Expanded.mode());
    assert_eq!(
        state.mode(),
        FoldPreset::Auto.mode(),
        "config must not overwrite the user's pick"
    );
}

#[test]
fn a_user_override_outranks_the_mode() {
    let mut state = FoldState::with_mode(FoldPreset::Expanded.mode());
    let key = FoldKey::Response(0);
    state.toggle(key.clone(), FoldContext::past(false)); // expanded → collapsed
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
    state.set_mode(FoldPreset::Auto.mode());
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
    state.set_mode(FoldPreset::Summary.mode());
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
}

#[test]
fn the_chip_owned_rows_ignore_every_mode() {
    for preset in FoldPreset::ALL {
        let state = FoldState::with_mode(preset.mode());
        for key in [
            FoldKey::Tail(0),
            FoldKey::ToolGroupTail("t".into()),
            FoldKey::SubagentTail("t".into()),
            FoldKey::Filtered(0),
        ] {
            for ctx in [FoldContext::past(true), FoldContext::last(true)] {
                assert!(!state.is_expanded(&key, ctx), "{preset:?} {key:?}");
            }
        }
    }
}

#[test]
fn chip_changes_clear_only_their_own_reveals() {
    let mut state = FoldState::default();
    state.set_all(
        [
            FoldKey::Tail(1),
            FoldKey::Tail(9),
            FoldKey::ToolGroupTail("t".into()),
            FoldKey::SubagentTail("t".into()),
            FoldKey::Filtered(1),
            FoldKey::Tool("t".into()),
        ],
        true,
    );

    assert!(state.clear_tail_reveals(TailLevel::Steps));
    assert!(!state.is_expanded(&FoldKey::Tail(1), FoldContext::past(false)));
    assert!(!state.is_expanded(&FoldKey::Tail(9), FoldContext::past(false)));
    for key in [
        FoldKey::ToolGroupTail("t".into()),
        FoldKey::SubagentTail("t".into()),
    ] {
        assert!(
            state.is_expanded(&key, FoldContext::past(false)),
            "the step level does not own the call level's reveal: {key:?}"
        );
    }
    assert!(state.clear_tail_reveals(TailLevel::Calls));
    for key in [
        FoldKey::ToolGroupTail("t".into()),
        FoldKey::SubagentTail("t".into()),
    ] {
        assert!(
            !state.is_expanded(&key, FoldContext::past(false)),
            "the call level owns both of its boundaries: {key:?}"
        );
    }
    assert!(
        state.is_expanded(&FoldKey::Filtered(1), FoldContext::past(false)),
        "the filter chip owns a separate reveal"
    );
    assert!(state.is_expanded(&FoldKey::Tool("t".into()), FoldContext::past(false)));

    assert!(state.clear_filter_reveals());
    assert!(!state.is_expanded(&FoldKey::Filtered(1), FoldContext::past(false)));
    assert!(state.is_expanded(&FoldKey::Tool("t".into()), FoldContext::past(false)));
    assert!(!state.clear_filter_reveals(), "a second clear is a no-op");
}

#[test]
fn a_tool_category_rule_narrows_the_tool_row() {
    use daruda_transcript::tool_category::ToolCategory;
    let mode = FoldPreset::Summary
        .mode()
        .with_rule(TurnPosition::Last, FoldBlock::Tool, BlockRule::Collapsed)
        .with_tool_rule(TurnPosition::Last, ToolCategory::Edit, BlockRule::Expanded);
    let state = FoldState::with_mode(mode);
    let key = FoldKey::Tool("edit".into());
    assert!(state.is_expanded(
        &key,
        FoldContext::last(false).with_tool_category(ToolCategory::Edit)
    ));
    assert!(!state.is_expanded(
        &key,
        FoldContext::last(false).with_tool_category(ToolCategory::Read)
    ));
}

/// A config written before `running` existed keeps its meaning: only the
/// named category opens, and running no longer opens the rest.
#[test]
fn a_legacy_category_config_opens_only_its_category() {
    use daruda_transcript::tool_category::ToolCategory;
    let mode = FoldMode::from_tokens([
        "summary",
        "last.response=expanded",
        "last.tool.edit=expanded",
    ]);
    let state = FoldState::with_mode(mode);
    let key = FoldKey::Tool("t".into());
    for active in [true, false] {
        let edit = FoldContext::last(active).with_tool_category(ToolCategory::Edit);
        let read = FoldContext::last(active).with_tool_category(ToolCategory::Read);
        assert!(state.is_expanded(&key, edit), "edit active={active}");
        assert!(!state.is_expanded(&key, read), "read active={active}");
    }
}

#[test]
fn a_held_response_stays_open_once_it_is_no_longer_the_newest() {
    let mut state = FoldState::default();
    let key = FoldKey::Response(0);
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
    state.hold_response(Some(0));
    assert!(state.is_expanded(&key, FoldContext::past(false)));
    assert!(
        !state.is_expanded(&FoldKey::Response(4), FoldContext::past(false)),
        "the hold covers one anchor, not every response"
    );
}

#[test]
fn a_second_hold_releases_the_first() {
    let mut state = FoldState::default();
    state.hold_response(Some(0));
    state.hold_response(Some(4));
    assert!(!state.is_expanded(&FoldKey::Response(0), FoldContext::past(false)));
    assert!(state.is_expanded(&FoldKey::Response(4), FoldContext::past(false)));
    state.hold_response(None);
    assert!(!state.is_expanded(&FoldKey::Response(4), FoldContext::past(false)));
}

/// A cut forgets what named the dropped items, and only that: the anchors
/// on what remains keep the rows the person is reading folded as they were.
#[test]
fn a_cut_forgets_only_what_named_the_dropped_items() {
    let index_of = |key: &FoldKey| match key {
        FoldKey::Response(ix) | FoldKey::UserPrompt(ix) => Some(*ix),
        _ => None,
    };
    let ctx = FoldContext::past(false);
    let mut state = FoldState::default();
    state.set_all([FoldKey::Response(1), FoldKey::Response(3)], true);
    state.hold_response(Some(1));
    state.settle_prompts_through(0);

    state.truncate(3, index_of);

    assert!(state.is_expanded(&FoldKey::Response(1), ctx), "kept item");
    assert!(
        !state.is_expanded(&FoldKey::Response(3), ctx),
        "the dropped item's override must not reach a later item at its index"
    );
    assert!(
        !state.is_expanded(&FoldKey::UserPrompt(0), FoldContext::last(false)),
        "a settled prompt above the cut stays folded"
    );

    state.truncate(1, index_of);
    assert!(
        !state.is_expanded(&FoldKey::Response(1), ctx),
        "the hold on a dropped response goes with it"
    );
}

#[test]
fn choosing_a_mode_releases_the_hold_but_not_a_user_override() {
    let mut state = FoldState::default();
    state.hold_response(Some(0));
    state.set_all([FoldKey::Response(4)], true);
    state.set_mode(FoldPreset::Summary.mode());
    assert!(
        !state.is_expanded(&FoldKey::Response(0), FoldContext::past(false)),
        "the mode chip outranks a machine-written hold"
    );
    assert!(
        state.is_expanded(&FoldKey::Response(4), FoldContext::past(false)),
        "an explicit user choice still outranks the mode"
    );
}

#[test]
fn a_user_collapse_outranks_the_hold() {
    let mut state = FoldState::default();
    state.hold_response(Some(0));
    let key = FoldKey::Response(0);
    state.toggle(key.clone(), FoldContext::past(false)); // expanded → collapsed
    assert!(!state.is_expanded(&key, FoldContext::past(false)));
}

#[test]
fn set_all_can_collapse_many_at_once() {
    let mut state = FoldState::default();
    let keys = [
        FoldKey::Assistant(0),
        FoldKey::Thinking(1),
        FoldKey::Tool("call-1".into()),
    ];
    state.set_all(keys.iter().cloned(), false);
    for key in &keys {
        assert!(!state.is_expanded(key, FoldContext::past(true)));
    }
}
