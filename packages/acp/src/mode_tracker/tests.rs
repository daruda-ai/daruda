use super::*;
use crate::model::ConfigOptionKindView;
use crate::model::{ConfigChoiceView, SessionModeView};

fn choice(id: &str) -> ConfigChoiceView {
    ConfigChoiceView {
        value: id.to_string(),
        name: id.to_uppercase(),
        description: None,
    }
}

fn mode_option(current: &str, ids: &[&str]) -> ConfigOptionView {
    ConfigOptionView {
        id: "mode".to_string(),
        name: "Mode".to_string(),
        description: None,
        category: ConfigOptionCategoryView::Mode,
        kind: ConfigOptionKindView::Select {
            current_value: current.to_string(),
            options: ids.iter().map(|id| choice(id)).collect(),
        },
    }
}

fn model_option() -> ConfigOptionView {
    ConfigOptionView {
        id: "model".to_string(),
        name: "Model".to_string(),
        description: None,
        category: ConfigOptionCategoryView::Model,
        kind: ConfigOptionKindView::Select {
            current_value: "sonnet".to_string(),
            options: vec![choice("sonnet")],
        },
    }
}

fn seeded(current: &str, ids: &[&str]) -> ModeTracker {
    let tracker = ModeTracker::default();
    tracker.seed(Some(ModeStateView {
        available: ids
            .iter()
            .map(|id| SessionModeView {
                id: id.to_string(),
                name: id.to_uppercase(),
                description: None,
            })
            .collect(),
        current: current.to_string(),
    }));
    tracker
}

#[test]
fn unseeded_tracker_is_inert() {
    let tracker = ModeTracker::default();
    assert_eq!(tracker.apply_current_mode("plan".to_string()), None);
    let fold = tracker.fold_config_options(vec![mode_option("plan", &["plan", "default"])]);
    assert_eq!(fold.mode, None, "a replayed update can't seed the tracker");
    assert!(fold.options.is_empty(), "the Mode entry is still stripped");
}

#[test]
fn a_modeless_agent_stays_modeless() {
    let tracker = ModeTracker::default();
    tracker.seed(None);
    assert_eq!(tracker.apply_current_mode("plan".to_string()), None);
    assert_eq!(
        tracker
            .fold_config_options(vec![mode_option("plan", &["plan"])])
            .mode,
        None,
        "mode support stays a connect-time decision"
    );
}

#[test]
fn current_mode_update_reports_only_real_changes() {
    let tracker = seeded("default", &["default", "plan"]);

    assert_eq!(
        tracker.apply_current_mode("default".to_string()),
        None,
        "re-reporting the mode already held is not a change"
    );
    let changed = tracker
        .apply_current_mode("plan".to_string())
        .expect("switching mode is a change");
    assert_eq!(changed.current, "plan");
    assert_eq!(
        changed.available.len(),
        2,
        "the id-only channel leaves the advertised list intact"
    );
}

#[test]
fn an_unadvertised_mode_id_is_still_believed() {
    // The agent is authoritative about the mode it is in; the list catches
    // up on the option channel. Dropping the id here is the drift this
    // tracker exists to prevent.
    let tracker = seeded("default", &["default", "plan"]);
    let changed = tracker
        .apply_current_mode("auto".to_string())
        .expect("an unknown id is applied, not dropped");
    assert_eq!(changed.current, "auto");
}

#[test]
fn config_options_refresh_the_list_and_strip_the_mode_entry() {
    let tracker = seeded("default", &["default", "plan"]);

    let fold = tracker.fold_config_options(vec![
        mode_option("auto", &["auto", "default", "plan"]),
        model_option(),
    ]);

    let mode = fold.mode.expect("the rebuilt list is a change");
    assert_eq!(mode.current, "auto");
    assert_eq!(
        mode.available
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["auto", "default", "plan"]
    );
    assert_eq!(
        fold.options
            .iter()
            .map(|o| o.id.as_str())
            .collect::<Vec<_>>(),
        ["model"],
        "the host never sees mode as a config option"
    );
}

#[test]
fn an_unchanged_mode_option_emits_nothing() {
    let tracker = seeded("default", &["default", "plan"]);
    // A model pick re-sends the whole set; mode rides along unchanged.
    let fold = tracker.fold_config_options(vec![
        mode_option("default", &["default", "plan"]),
        model_option(),
    ]);
    assert_eq!(fold.mode, None, "no mode traffic for a model-only change");
    assert_eq!(fold.options.len(), 1);
}

#[test]
fn an_option_set_without_a_mode_entry_leaves_the_state_alone() {
    let tracker = seeded("plan", &["default", "plan"]);
    let fold = tracker.fold_config_options(vec![model_option()]);
    assert_eq!(fold.mode, None);
    assert_eq!(
        tracker.apply_current_mode("default".to_string()),
        Some(ModeStateView {
            available: vec![
                SessionModeView {
                    id: "default".to_string(),
                    name: "DEFAULT".to_string(),
                    description: None,
                },
                SessionModeView {
                    id: "plan".to_string(),
                    name: "PLAN".to_string(),
                    description: None,
                },
            ],
            current: "default".to_string(),
        }),
        "the seeded list survived an unrelated option change"
    );
}

#[test]
fn an_empty_mode_option_keeps_the_last_known_good_list() {
    let tracker = seeded("plan", &["default", "plan"]);
    let fold = tracker.fold_config_options(vec![mode_option("plan", &[])]);
    assert_eq!(fold.mode, None);
    assert_eq!(
        tracker
            .apply_current_mode("default".to_string())
            .map(|s| s.available.len()),
        Some(2),
        "an empty selector is treated as an adapter transient"
    );
}

#[test]
fn strip_mode_options_leaves_other_categories() {
    let stripped = strip_mode_options(vec![mode_option("plan", &["plan"]), model_option()]);
    assert_eq!(stripped.len(), 1);
    assert_eq!(stripped[0].category, ConfigOptionCategoryView::Model);
}
