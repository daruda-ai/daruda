use super::*;
use serde_json::json;

fn windows_of(value: &Value) -> Vec<(u64, WindowScope, f32)> {
    parse_usage(value, None)
        .windows
        .into_iter()
        .map(|w| (w.window.as_secs(), w.scope, w.utilization))
        .collect()
}

#[test]
fn parse_maps_both_windows_to_their_lengths() {
    let body = json!({
        "five_hour": { "utilization": 68.2, "resets_at": "2026-05-07T15:00:00Z" },
        "seven_day": { "utilization": 31.4, "resets_at": "2026-05-10T00:00:00Z" },
    });
    let usage = parse_usage(&body, None);
    assert_eq!(usage.recipe, AccountRecipeId::Claude);
    assert_eq!(usage.windows.len(), 2);
    assert_eq!(usage.windows[0].window, FIVE_HOURS);
    assert!((usage.windows[0].utilization - 68.2).abs() < 1e-3);
    assert!(usage.windows[0].resets_at.is_some());
    assert_eq!(usage.windows[1].window, SEVEN_DAYS);
    assert!(usage.fetched_at.is_some());
}

#[test]
fn parse_marks_the_opus_window_by_scope_since_it_shares_the_weekly_length() {
    let body = json!({
        "seven_day": { "utilization": 31.4 },
        "seven_day_opus": { "utilization": 12.5 },
    });
    assert_eq!(
        windows_of(&body),
        [
            (SEVEN_DAYS.as_secs(), WindowScope::Overall, 31.4),
            (SEVEN_DAYS.as_secs(), WindowScope::Opus, 12.5),
        ]
    );
}

#[test]
fn parse_skips_a_null_window() {
    let body = json!({ "five_hour": null, "seven_day": { "utilization": 10.0 } });
    assert_eq!(
        windows_of(&body),
        [(SEVEN_DAYS.as_secs(), WindowScope::Overall, 10.0)]
    );
}

#[test]
fn parse_clamps_out_of_range_utilization() {
    let body = json!({
        "five_hour": { "utilization": -5.0 },
        "seven_day": { "utilization": 150.0 },
    });
    assert_eq!(
        windows_of(&body),
        [
            (FIVE_HOURS.as_secs(), WindowScope::Overall, 0.0),
            (SEVEN_DAYS.as_secs(), WindowScope::Overall, 100.0),
        ]
    );
}
