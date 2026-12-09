use super::*;

struct Sum;

impl Machine for Sum {
    type State = u64;
    type Event = u64;
    type Rejected = std::fmt::Error;

    fn check(_: &u64, event: &u64) -> Result<(), std::fmt::Error> {
        if *event == 0 {
            Err(std::fmt::Error)
        } else {
            Ok(())
        }
    }

    fn apply(state: &mut u64, event: &u64) {
        *state += event;
    }
}

fn line(seq: u64, event: u64) -> String {
    format!("{{\"v\":1,\"seq\":{seq},\"at_ms\":0,\"kind\":\"event\",\"event\":{event}}}\n")
}

fn base() -> Base<u64> {
    Base {
        state: 0,
        seq: 0,
        epoch: 0,
    }
}

#[test]
fn lines_split_at_newlines_and_report_a_fragment() {
    let (lines, fragment) = split_lines(b"a\nbc\nd");
    assert_eq!(lines, vec![(0, &b"a"[..]), (2, &b"bc"[..])]);
    assert_eq!(fragment, Some(5));
    assert_eq!(split_lines(b"a\n").1, None);
}

#[test]
fn whole_records_replay_in_order() {
    let log = line(1, 2) + &line(2, 3);
    let replayed = replay::<Sum>(log.as_bytes(), base(), drop).unwrap();
    assert_eq!(
        (replayed.state, replayed.last_seq, replayed.torn),
        (5, 2, false)
    );
    assert_eq!(replayed.whole_len, log.len() as u64);
}

#[test]
fn a_seq_gap_is_corrupt() {
    let log = line(1, 2) + &line(3, 3);
    assert!(matches!(
        replay::<Sum>(log.as_bytes(), base(), drop),
        Err(OpenError::Corrupt { line: 2 })
    ));
}

#[test]
fn an_unparseable_last_line_is_torn() {
    let log = line(1, 2) + "garbage\n";
    let replayed = replay::<Sum>(log.as_bytes(), base(), drop).unwrap();
    assert!(replayed.torn);
    assert_eq!(replayed.whole_len, line(1, 2).len() as u64);
}

/// An event this build cannot parse, after an `opened` naming a newer
/// schema, is a newer log, not a corrupt one.
#[test]
fn a_newer_schema_is_too_new_not_corrupt() {
    let opened = "{\"v\":1,\"seq\":1,\"at_ms\":0,\"kind\":\"opened\",\"epoch\":1,\"build\":\"b\",\"schema\":2}\n";
    let log = opened.to_owned()
        + "{\"v\":1,\"seq\":2,\"at_ms\":0,\"kind\":\"event\",\"event\":\"new\"}\n";
    assert!(matches!(
        replay::<Sum>(log.as_bytes(), base(), drop),
        Err(OpenError::TooNew {
            what: crate::error::Versioned::Schema,
            found: 2,
            supported: 1
        })
    ));
}

#[test]
fn whole_records_are_handed_over_in_order() {
    let log = line(1, 2) + &line(2, 3) + "{\"v\":1,\"seq\":3";
    let mut seqs = Vec::new();
    let replayed = replay::<Sum>(log.as_bytes(), base(), |record| seqs.push(record.seq)).unwrap();
    assert_eq!(seqs, vec![1, 2]);
    assert!(replayed.torn);
}

#[test]
#[should_panic(expected = "fails its own precondition")]
fn a_replayed_record_that_fails_check_panics_in_tests() {
    let _ = replay::<Sum>(line(1, 0).as_bytes(), base(), drop);
}
