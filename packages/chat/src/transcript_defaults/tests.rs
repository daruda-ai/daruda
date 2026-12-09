use super::*;
use daruda_transcript::display_filter::FilterFacet;
use daruda_transcript::fold_mode::FoldPreset;

fn definition() -> AgentDefinition {
    AgentDefinition::claude_default()
}

fn reader() -> ReaderDefaults {
    ReaderDefaults::from_config(&AgentConfig::default())
}

/// No catalog entry at all and an entry that states nothing read alike:
/// both mean "this agent has no opinion", which is the built-in value.
#[test]
fn an_entry_that_states_nothing_yields_the_built_in_defaults() {
    for entry in [None, Some(definition())] {
        let defaults = TranscriptDefaults::resolve(entry.as_ref(), reader());
        assert_eq!(defaults.tail, StepWindow::default());
        assert_eq!(defaults.fold_mode, FoldMode::default());
        assert_eq!(defaults.filter, DisplayFilter::default());
    }
}

#[test]
fn every_axis_takes_the_value_the_entry_states() {
    let definition = AgentDefinition {
        tail_window: Some(3),
        tail_window_calls: Some(10),
        fold_mode: Some(vec!["expanded".to_string()]),
        display_filter: Some(vec![FilterFacet::Tools.token().to_string()]),
        ..definition()
    };
    let defaults = TranscriptDefaults::resolve(Some(&definition), reader());
    assert_eq!(
        defaults.tail,
        StepWindow {
            steps: TailWindow::Last(3),
            calls: TailWindow::Last(10),
        }
    );
    assert_eq!(defaults.fold_mode, FoldPreset::Expanded.mode());
    assert_eq!(
        defaults.filter,
        DisplayFilter::from_tokens([FilterFacet::Tools.token()])
    );
}

/// The axes are independent: stating one leaves the other two on the
/// built-in value rather than dragging them along.
#[test]
fn one_axis_stated_leaves_the_others_built_in() {
    let definition = AgentDefinition {
        tail_window: Some(1),
        tail_window_calls: None,
        ..definition()
    };
    let defaults = TranscriptDefaults::resolve(Some(&definition), reader());
    assert_eq!(
        defaults.tail,
        StepWindow {
            steps: TailWindow::Last(1),
            // The axis's own two levels are independent too: an entry that
            // states the steps says nothing about the calls inside them.
            calls: TailWindow::All,
        },
        "the stated one"
    );
    assert_eq!(defaults.fold_mode, FoldMode::default(), "built-in");
    assert_eq!(defaults.filter, DisplayFilter::default(), "built-in");
}

/// Either level can be the only one stated.
#[test]
fn the_call_level_can_be_stated_alone() {
    let definition = AgentDefinition {
        tail_window: None,
        tail_window_calls: Some(5),
        ..definition()
    };
    let defaults = TranscriptDefaults::resolve(Some(&definition), reader());
    assert_eq!(
        defaults.tail,
        StepWindow {
            steps: TailWindow::All,
            calls: TailWindow::Last(5),
        }
    );
}

/// The filter's empty list is a value, not an absence: unchecking every box
/// must not read back as "show everything".
#[test]
fn an_empty_filter_list_is_not_the_unfiltered_default() {
    let emptied = AgentDefinition {
        display_filter: Some(Vec::new()),
        ..definition()
    };
    let empty = TranscriptDefaults::resolve(Some(&emptied), reader()).filter;
    let absent = TranscriptDefaults::resolve(None, reader()).filter;
    assert_ne!(empty, absent);
    assert!(absent.shows_everything());
    assert!(
        FilterFacet::ALL
            .into_iter()
            .all(|facet| !empty.contains(facet)),
        "an empty list names an empty visible set"
    );
}

/// An empty `fold_mode` list resolves to the built-in matrix — unlike the
/// filter, the fold reader starts from that matrix rather than from
/// nothing, so the list has no "names an empty set" reading to protect.
#[test]
fn an_empty_fold_list_is_the_built_in_matrix() {
    let emptied = AgentDefinition {
        fold_mode: Some(Vec::new()),
        ..definition()
    };
    assert_eq!(
        TranscriptDefaults::resolve(Some(&emptied), reader()).fold_mode,
        FoldMode::default()
    );
}

/// A stated value the pickers cannot name still resolves — the entry is
/// the only layer, so a hand-written matrix has to survive the read.
#[test]
fn a_hand_written_fold_matrix_resolves() {
    let tuned = AgentDefinition {
        fold_mode: Some(vec![
            "summary".to_string(),
            "past.thinking=collapsed".to_string(),
        ]),
        ..definition()
    };
    let mode = TranscriptDefaults::resolve(Some(&tuned), reader()).fold_mode;
    assert_eq!(mode.preset(), None, "a matrix, not a preset");
    assert_eq!(
        mode.rule(
            daruda_transcript::fold_mode::TurnPosition::Past,
            daruda_transcript::fold_mode::FoldBlock::Thinking,
        ),
        Some(daruda_transcript::fold_mode::BlockRule::Collapsed)
    );
}

/// The summary style is app-wide: it comes from `[agent]` and reaches
/// every pane whatever its agent's catalog entry states.
#[test]
fn the_tool_summary_style_follows_the_agent_section() {
    assert_eq!(reader().tool_summary, ToolSummaryStyle::Labeled);
    let compact = ReaderDefaults::from_config(&AgentConfig {
        tool_summary_labels: false,
        ..AgentConfig::default()
    });
    assert_eq!(compact.tool_summary, ToolSummaryStyle::Compact);
    for entry in [None, Some(definition())] {
        let defaults = TranscriptDefaults::resolve(entry.as_ref(), compact);
        assert_eq!(defaults.tool_summary, ToolSummaryStyle::Compact);
    }
}

#[test]
fn a_compact_segment_is_the_bare_count() {
    let words = |n: usize| format!("{n} commands");
    assert_eq!(ToolSummaryStyle::Compact.segment(3, words), "3");
    assert_eq!(ToolSummaryStyle::Labeled.segment(3, words), "3 commands");
}
