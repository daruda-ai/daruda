use super::*;

#[test]
fn default_is_live() {
    let lock = ViewportLock::default();
    assert!(!lock.is_locked());
    assert_eq!(lock.anchor(), None);
}

#[test]
fn at_live_edge_follows_the_bottom_within_slack() {
    for (offset, rows, total, slack, live) in [
        // Last visible row is the last content row (offset + rows == total).
        (10, 24, 34, 0, true),
        (10, 24, 34, 1, true),
        // One row above the bottom: pinned with slack 0, live with slack 1.
        (9, 24, 34, 0, false),
        (9, 24, 34, 1, true),
        (8, 24, 34, 1, false),
        // total < slack must not underflow and reads as live (everything fits).
        (0, 24, 2, 1, true),
        (0, 24, 0, 1, true),
    ] {
        assert_eq!(
            at_live_edge(offset, rows, total, slack),
            live,
            "offset {offset}, rows {rows}, total {total}, slack {slack}"
        );
    }
}

#[test]
fn lock_stores_anchor() {
    let mut lock = ViewportLock::default();
    lock.lock(12345);
    assert!(lock.is_locked());
    assert_eq!(lock.anchor(), Some(12345));
}

#[test]
fn unlock_returns_to_live() {
    let mut lock = ViewportLock::default();
    lock.lock(100);
    lock.unlock();
    assert!(!lock.is_locked());
    assert_eq!(lock.anchor(), None);
}

#[test]
fn repeated_lock_overwrites_anchor() {
    let mut lock = ViewportLock::default();
    lock.lock(100);
    lock.lock(200);
    assert_eq!(lock.anchor(), Some(200));
}

#[test]
fn unlock_when_already_live_is_noop() {
    let mut lock = ViewportLock::default();
    lock.unlock();
    assert!(!lock.is_locked());
}

#[test]
fn is_locked_and_anchor_stay_in_sync() {
    // The invariant: is_locked() == anchor().is_some().
    // A Pinned state always has an anchor; Live never does.
    let mut lock = ViewportLock::default();
    assert_eq!(lock.is_locked(), lock.anchor().is_some());
    lock.lock(42);
    assert_eq!(lock.is_locked(), lock.anchor().is_some());
    lock.unlock();
    assert_eq!(lock.is_locked(), lock.anchor().is_some());
}
