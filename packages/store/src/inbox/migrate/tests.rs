use super::*;
use daruda_runlog::testing::{assert_machine_laws, enumerate_crashes};

const FIRST: &str = "0123456789abcdef0123456789abcdef";
const SECOND: &str = "fedcba9876543210fedcba9876543210";

#[test]
fn source_capture_obeys_machine_laws_and_survives_all_crash_points() {
    let states = [
        Attribution::default(),
        Attribution {
            captured: Some(Captured {
                bot: FIRST.into(),
                next_offset: 42,
            }),
        },
    ];
    let events = vec![
        SourceEvent::Captured {
            bot: FIRST.into(),
            next_offset: 42,
        },
        SourceEvent::Captured {
            bot: SECOND.into(),
            next_offset: 0,
        },
        SourceEvent::Captured {
            bot: FIRST.into(),
            next_offset: -1,
        },
        SourceEvent::Captured {
            bot: "not-a-digest".into(),
            next_offset: 0,
        },
    ];
    assert_machine_laws::<SourceMachine>(&states, &events);
    assert!(enumerate_crashes::<SourceMachine>(events).cases > 0);
}

#[test]
fn capture_before_inbox_initialization_never_moves_to_a_later_bot() {
    let data = tempfile::tempdir().unwrap();
    let file = crate::telegram::telegram_state_path_in(data.path());
    std::fs::write(&file, b"{\"update_offset\":42}").unwrap();
    let first = telegram_for_bot(data.path(), FIRST, "test").unwrap();
    assert_eq!(first.monotonic[&ChannelKey::new("telegram")], 41);
    std::fs::write(&file, b"{\"update_offset\":999}").unwrap();
    assert!(
        telegram_for_bot(data.path(), SECOND, "test")
            .unwrap()
            .monotonic
            .is_empty()
    );
    let restarted = telegram_for_bot(data.path(), FIRST, "test").unwrap();
    assert_eq!(restarted, first);
}

#[test]
fn consuming_a_missing_or_zero_source_prevents_later_reimport() {
    for present in [false, true] {
        let data = tempfile::tempdir().unwrap();
        let file = crate::telegram::telegram_state_path_in(data.path());
        if present {
            std::fs::write(&file, b"{\"update_offset\":0}").unwrap();
        }
        let first = telegram_for_bot(data.path(), FIRST, "test").unwrap();
        assert_eq!(first.monotonic[&ChannelKey::new("telegram")], -1);
        std::fs::write(&file, b"{\"update_offset\":999}").unwrap();
        assert!(
            telegram_for_bot(data.path(), SECOND, "test")
                .unwrap()
                .monotonic
                .is_empty()
        );
        assert_eq!(telegram_for_bot(data.path(), FIRST, "test").unwrap(), first);
    }
}

/// A replaced Telegram worker can still be attributing the source when its
/// replacement starts. Concurrent callers must leave one readable journal and
/// agree on the seed; unserialized writers number their records alike, and
/// the journal then refuses every later open. Staggered starts let one caller
/// open after another has written.
#[test]
fn concurrent_attribution_leaves_one_readable_journal() {
    const CALLERS: u64 = 4;
    for round in 0..50u64 {
        let data = tempfile::tempdir().unwrap();
        let file = crate::telegram::telegram_state_path_in(data.path());
        std::fs::write(&file, b"{\"update_offset\":42}").unwrap();
        let start = std::sync::Barrier::new(CALLERS as usize);
        let seeds: Vec<_> = std::thread::scope(|scope| {
            let callers: Vec<_> = (0..CALLERS)
                .map(|n| {
                    let (start, data) = (&start, &data);
                    scope.spawn(move || {
                        start.wait();
                        std::thread::sleep(std::time::Duration::from_micros(n * round * 7));
                        telegram_for_bot(data.path(), FIRST, "test")
                    })
                })
                .collect();
            callers
                .into_iter()
                .map(|caller| caller.join().unwrap().unwrap())
                .collect()
        });
        let reopened = telegram_for_bot(data.path(), FIRST, "test").unwrap();
        assert_eq!(reopened.monotonic[&ChannelKey::new("telegram")], 41);
        assert!(seeds.iter().all(|seed| *seed == reopened), "{seeds:?}");
    }
}
