use super::*;

fn lane(id: u64) -> LaneRef {
    LaneRef {
        project: 1,
        lane: id,
    }
}

#[test]
fn what_is_held_is_only_the_lane_it_was_read_for() {
    let mut cache: LaneCache<u32> = LaneCache::default();
    assert_eq!(cache.get(lane(1)), None, "nothing read yet");
    cache.put(lane(1), 7);
    assert_eq!(cache.get(lane(1)), Some(&7));
    assert_eq!(
        cache.get(lane(2)),
        None,
        "another lane's answer is not this one's"
    );
}

/// The rule worth a test: a run in another lane must not throw away the
/// listing for the lane on screen.
#[test]
fn invalidating_for_a_lane_leaves_another_lanes_answer_alone() {
    let mut cache: LaneCache<u32> = LaneCache::default();
    cache.put(lane(1), 7);
    cache.invalidate_for(lane(2));
    assert_eq!(
        cache.get(lane(1)),
        Some(&7),
        "not that lane's, so untouched"
    );
    cache.invalidate_for(lane(1));
    assert_eq!(cache.get(lane(1)), None);
}

#[test]
fn invalidating_outright_drops_whichever_lane_it_was() {
    let mut cache: LaneCache<u32> = LaneCache::default();
    cache.put(lane(3), 7);
    cache.invalidate();
    assert_eq!(cache.get(lane(3)), None);
}

/// A read is claimed once, and what it finds is dropped when the lane's
/// answer went wrong while it was under way.
#[test]
fn a_read_overtaken_by_an_invalidation_lands_nothing() {
    let mut cache: LaneCache<u32> = LaneCache::default();
    let ticket = cache.begin_read(lane(1)).expect("nothing held");
    assert_eq!(cache.begin_read(lane(1)), None, "already under way");
    cache.invalidate_for(lane(1));
    assert!(
        !cache.finish_read(lane(1), ticket, 7),
        "stale before it landed"
    );
    assert_eq!(cache.get(lane(1)), None);

    let ticket = cache.begin_read(lane(1)).expect("a fresh read");
    cache.invalidate_for(lane(2));
    assert!(
        cache.finish_read(lane(1), ticket, 9),
        "another lane's change"
    );
    assert_eq!(cache.get(lane(1)), Some(&9));
    assert_eq!(cache.begin_read(lane(1)), None, "held, nothing to read");
}

/// A wrong value stays on screen until its re-read lands, and a re-read
/// that found the same thing changes nothing drawn.
#[test]
fn a_re_read_keeps_the_old_value_shown_until_it_lands() {
    let mut cache: LaneCache<u32> = LaneCache::default();
    cache.put(lane(1), 7);
    cache.invalidate_for(lane(1));
    assert_eq!(cache.get(lane(1)), None, "wrong, so read again");
    assert_eq!(cache.shown(lane(1)), Some(&7), "but not blanked");
    let ticket = cache.begin_read(lane(1)).expect("a re-read");
    assert!(!cache.finish_read(lane(1), ticket, 7), "the same, no frame");
    assert_eq!(cache.get(lane(1)), Some(&7));
    assert_eq!(cache.shown(lane(2)), None, "never another lane's");
}

/// A change to every lane, or a value put by hand, also overtakes a read;
/// and a first read lands even when it found nothing.
#[test]
fn a_read_lands_once_and_only_while_current() {
    let mut cache: LaneCache<Vec<u32>> = LaneCache::default();
    let ticket = cache.begin_read(lane(1)).unwrap();
    cache.invalidate();
    assert!(!cache.finish_read(lane(1), ticket, vec![1]));

    let ticket = cache.begin_read(lane(1)).unwrap();
    cache.put(lane(1), vec![2]);
    assert!(
        !cache.finish_read(lane(1), ticket, vec![1]),
        "the put is newer"
    );
    assert_eq!(cache.get(lane(1)), Some(&vec![2]));

    let ticket = cache.begin_read(lane(2)).unwrap();
    assert!(
        cache.finish_read(lane(2), ticket, Vec::new()),
        "empty is news"
    );
}

/// A cache slot cannot expose another lane's value. The page keeps a
/// separate slot in each LaneScoped, including during aggregate browsing.
#[test]
fn a_second_lane_takes_the_place_of_the_first() {
    let mut cache: LaneCache<u32> = LaneCache::default();
    cache.put(lane(1), 7);
    cache.put(lane(2), 9);
    assert_eq!(cache.get(lane(2)), Some(&9));
    assert_eq!(cache.get(lane(1)), None);
}
