use super::*;
use daruda_store::observability::error_report::ErrorSeverity;
use std::time::Duration;

fn report(title: &str, severity: ErrorSeverity, dedup: Option<&str>) -> ErrorReport {
    let mut b = ErrorReport::new(title)
        .severity(severity)
        .message(format!("synthetic: {title}"));
    if let Some(k) = dedup {
        b = b.dedup(k);
    }
    b.build()
}

fn t0() -> Instant {
    Instant::now()
}

#[test]
fn push_appends_and_increments_count_on_dedup() {
    let mut q = ErrorToastQueue::new(3);
    let now = t0();

    q.push(report("First", ErrorSeverity::Error, Some("k1")), now);
    q.push(report("Second", ErrorSeverity::Warning, Some("k2")), now);
    q.push(report("First again", ErrorSeverity::Error, Some("k1")), now);

    assert_eq!(q.len(), 2, "second push with same key dedupes");
    let toasts: Vec<_> = q.iter().collect();
    // Existing position preserved (k1 entry stays first), but the
    // payload is the most recent.
    assert_eq!(toasts[0].repeat_count, 2);
    assert_eq!(toasts[0].report.title, "First again");
    assert_eq!(toasts[1].repeat_count, 1);
    assert_eq!(toasts[1].report.title, "Second");
}

#[test]
fn push_without_dedup_key_never_merges() {
    let mut q = ErrorToastQueue::new(3);
    let now = t0();
    q.push(report("A", ErrorSeverity::Info, None), now);
    q.push(report("B", ErrorSeverity::Info, None), now);
    assert_eq!(q.len(), 2);
}

#[test]
fn capacity_evicts_oldest_when_full() {
    let mut q = ErrorToastQueue::new(3);
    let now = t0();
    q.push(report("A", ErrorSeverity::Error, Some("a")), now);
    q.push(report("B", ErrorSeverity::Error, Some("b")), now);
    q.push(report("C", ErrorSeverity::Error, Some("c")), now);
    q.push(report("D", ErrorSeverity::Error, Some("d")), now);

    let titles: Vec<&str> = q.iter().map(|t| t.report.title.as_str()).collect();
    assert_eq!(titles, vec!["B", "C", "D"], "A should be evicted");
    assert_eq!(q.len(), 3);
}

#[test]
fn expire_tick_drops_severity_appropriate_window() {
    let mut q = ErrorToastQueue::new(3);
    let t0 = t0();
    q.push(report("info", ErrorSeverity::Info, Some("i")), t0);
    q.push(report("warn", ErrorSeverity::Warning, Some("w")), t0);
    q.push(report("err", ErrorSeverity::Error, Some("e")), t0);

    // Just past Info's 5 s — only `info` expires.
    let t1 = t0 + Duration::from_secs(6);
    assert!(q.expire_tick(t1));
    let titles: Vec<&str> = q.iter().map(|t| t.report.title.as_str()).collect();
    assert_eq!(titles, vec!["warn", "err"]);

    // Past Warning's 8 s — `warn` expires too, `err` (30 s) stays.
    let t2 = t0 + Duration::from_secs(10);
    assert!(q.expire_tick(t2));
    let titles: Vec<&str> = q.iter().map(|t| t.report.title.as_str()).collect();
    assert_eq!(titles, vec!["err"]);

    // Past Error's 30 s.
    let t3 = t0 + Duration::from_secs(31);
    assert!(q.expire_tick(t3));
    assert!(q.is_empty());
}

#[test]
fn dedup_refreshes_expires_at_so_repeat_keeps_toast_alive() {
    let mut q = ErrorToastQueue::new(3);
    let t0 = t0();
    q.push(report("flap", ErrorSeverity::Info, Some("flap")), t0);

    // 4 s in — push the same key again. The 5 s window resets.
    let t1 = t0 + Duration::from_secs(4);
    q.push(report("flap", ErrorSeverity::Info, Some("flap")), t1);

    // 6 s after t0 = only 2 s after the refresh — toast still alive.
    let t2 = t0 + Duration::from_secs(6);
    assert!(!q.expire_tick(t2));
    assert_eq!(q.len(), 1);
    assert_eq!(q.iter().next().unwrap().repeat_count, 2);

    // 10 s after t0 = 6 s after refresh — past Info window.
    let t3 = t0 + Duration::from_secs(10);
    assert!(q.expire_tick(t3));
    assert!(q.is_empty());
}

#[test]
fn dismiss_id_removes_specific_toast() {
    let mut q = ErrorToastQueue::new(3);
    let now = t0();
    q.push(report("A", ErrorSeverity::Info, Some("a")), now);
    q.push(report("B", ErrorSeverity::Info, Some("b")), now);
    q.push(report("C", ErrorSeverity::Info, Some("c")), now);

    let b_id = q.iter().find(|t| t.report.title == "B").unwrap().id;
    assert!(q.dismiss_id(b_id));
    let titles: Vec<&str> = q.iter().map(|t| t.report.title.as_str()).collect();
    assert_eq!(titles, vec!["A", "C"]);

    assert!(
        !q.dismiss_id(b_id),
        "dismissing the same id twice is a no-op",
    );
    assert!(
        !q.dismiss_id(9999),
        "unknown id (e.g. already auto-expired) is a no-op",
    );
}

/// Regression: stable ids prevent the dismiss-vs-expire race —
/// a click captures the id at render time, so even if an unrelated
/// auto-expire shifts indices between click and handler, the
/// dismissed toast is still the one the user pressed.
#[test]
fn dismiss_id_survives_concurrent_expire() {
    let mut q = ErrorToastQueue::new(3);
    let t0 = t0();
    // A is Info (5 s window), B is Warning (8 s window). At t0+6s
    // A expires but B still has 2 s of life left.
    q.push(report("A", ErrorSeverity::Info, Some("a")), t0);
    q.push(report("B", ErrorSeverity::Warning, Some("b")), t0);
    let b_id = q.iter().find(|t| t.report.title == "B").unwrap().id;

    // Simulate the timeline: user observed B at index 1, then A
    // expires before the click handler runs. Index 1 is now stale
    // and would dismiss the wrong toast under the index-based API.
    q.expire_tick(t0 + std::time::Duration::from_secs(6));
    assert_eq!(q.len(), 1);
    assert_eq!(q.iter().next().unwrap().report.title, "B");

    // Stable id still hits B even though its position shifted.
    assert!(
        q.dismiss_id(b_id),
        "stable id removes B even after A expired",
    );
    assert!(q.is_empty());
}
