use std::collections::BTreeMap;

use super::*;
use crate::error::Versioned;

fn state() -> BTreeMap<String, u32> {
    BTreeMap::from([("b".into(), 2), ("a".into(), 1)])
}

#[test]
fn a_snapshot_round_trips() {
    let bytes = encode(&state(), 1, 7, 3).unwrap();
    assert_eq!(
        decode(&bytes, 1).unwrap(),
        Decoded::Whole(Base {
            state: state(),
            seq: 7,
            epoch: 3
        })
    );
}

#[test]
fn an_edited_state_fails_its_checksum() {
    let bytes = encode(&state(), 1, 7, 3).unwrap();
    let edited = String::from_utf8(bytes)
        .unwrap()
        .replace("\"a\":1", "\"a\":9");
    assert_eq!(
        decode::<BTreeMap<String, u32>>(edited.as_bytes(), 1).unwrap(),
        Decoded::Broken
    );
}

#[test]
fn a_newer_version_is_reported_before_its_shape_is_read() {
    let bytes = format!("{{\"v\":{},\"anything\":true}}", FORMAT_VERSION + 1);
    assert!(matches!(
        decode::<u32>(bytes.as_bytes(), 1),
        Err(OpenError::TooNew {
            what: Versioned::Format,
            found,
            supported: FORMAT_VERSION,
        }) if found == FORMAT_VERSION + 1
    ));
}

/// A state this build cannot parse, from a newer schema, is refused as
/// too new rather than read as broken and fallen back past.
#[test]
fn a_newer_schema_is_too_new_even_when_its_state_does_not_parse() {
    let bytes = encode(&"a new shape", 3, 7, 3).unwrap();
    assert!(matches!(
        decode::<BTreeMap<String, u32>>(&bytes, 2),
        Err(OpenError::TooNew {
            what: Versioned::Schema,
            found: 3,
            supported: 2
        })
    ));
}

#[test]
fn a_snapshot_without_a_schema_is_read_as_the_first() {
    let bytes = encode(&state(), 1, 7, 3).unwrap();
    let unversioned = String::from_utf8(bytes)
        .unwrap()
        .replace("\"schema\":1,", "");
    assert!(matches!(
        decode::<BTreeMap<String, u32>>(unversioned.as_bytes(), 1),
        Ok(Decoded::Whole(_))
    ));
}

#[test]
fn a_truncated_file_is_broken() {
    let bytes = encode(&state(), 1, 7, 3).unwrap();
    assert_eq!(
        decode::<BTreeMap<String, u32>>(&bytes[..bytes.len() / 2], 1).unwrap(),
        Decoded::Broken
    );
}
