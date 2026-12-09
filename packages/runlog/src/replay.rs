//! Strict reading of one generation's log on open: versions first, then
//! every record in seq order. Only a torn last line is tolerated.

use crate::error::OpenError;
use crate::machine::Machine;
use crate::record::{Body, Record, VersionProbe};
use crate::snapshot::Base;

/// The log replayed onto its generation's base.
pub(crate) struct Replayed<S> {
    pub state: S,
    pub last_seq: u64,
    pub epoch: u64,
    pub records: u64,
    /// Bytes of whole records; anything after is a torn tail to cut.
    pub whole_len: u64,
    pub torn: bool,
}

/// Lines with their start offsets, and whether the final one lacks its
/// newline.
fn split_lines(log: &[u8]) -> (Vec<(usize, &[u8])>, Option<usize>) {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < log.len() {
        match log[start..].iter().position(|&byte| byte == b'\n') {
            Some(end) => {
                lines.push((start, &log[start..start + end]));
                start += end + 1;
            }
            None => return (lines, Some(start)),
        }
    }
    (lines, None)
}

/// Refuse a log any of whose lines a newer build wrote: its envelope, or
/// an `opened` record naming a newer machine schema. Read before any line
/// is trusted or anything is cut, so a newer log is never called corrupt.
pub(crate) fn admit<M: Machine>(log: &[u8]) -> Result<(), OpenError> {
    let (lines, fragment) = split_lines(log);
    let fragment_line = fragment.map(|start| &log[start..]);
    for line in lines.iter().map(|(_, line)| *line).chain(fragment_line) {
        if let Ok(probe) = serde_json::from_slice::<VersionProbe>(line) {
            probe.admit(M::SCHEMA)?;
        }
    }
    Ok(())
}

/// Replay `log` onto `base`, handing each whole record to `seen` in order.
pub(crate) fn replay<M: Machine>(
    log: &[u8],
    base: Base<M::State>,
    mut seen: impl FnMut(Record<M::Event>),
) -> Result<Replayed<M::State>, OpenError> {
    admit::<M>(log)?;
    let (lines, fragment) = split_lines(log);

    let mut replayed = Replayed {
        state: base.state,
        last_seq: base.seq,
        epoch: base.epoch,
        records: 0,
        whole_len: log.len() as u64,
        torn: false,
    };
    if let Some(start) = fragment {
        replayed.whole_len = start as u64;
        replayed.torn = true;
    }

    for (index, &(start, line)) in lines.iter().enumerate() {
        let number = index as u64 + 1;
        let is_last = index + 1 == lines.len() && fragment.is_none();
        let record = match serde_json::from_slice::<Record<serde_json::Value>>(line) {
            Ok(record) => record,
            Err(_) if is_last => {
                replayed.whole_len = start as u64;
                replayed.torn = true;
                break;
            }
            Err(_) => return Err(OpenError::Corrupt { line: number }),
        };
        if record.seq != replayed.last_seq + 1 {
            return Err(OpenError::Corrupt { line: number });
        }
        let body = match record.body {
            Body::Opened {
                epoch,
                build,
                schema,
            } => {
                replayed.epoch = replayed.epoch.max(epoch);
                Body::Opened {
                    epoch,
                    build,
                    schema,
                }
            }
            Body::Event { event } => {
                let event: M::Event = serde_json::from_value(event)
                    .map_err(|_| OpenError::Corrupt { line: number })?;
                check_replayed::<M>(&replayed.state, &event, number);
                M::apply(&mut replayed.state, &event);
                Body::Event { event }
            }
        };
        replayed.last_seq = record.seq;
        replayed.records += 1;
        seen(Record {
            v: record.v,
            seq: record.seq,
            at_ms: record.at_ms,
            body,
        });
    }
    Ok(replayed)
}

/// Records were checked when written; a test process re-checks them so a
/// machine whose `check` and `apply` disagree fails loudly. A shipping binary
/// never panics on a log it already accepted.
fn check_replayed<M: Machine>(state: &M::State, event: &M::Event, line: u64) {
    if !daruda_core::isolation::isolated() {
        return;
    }
    if let Err(rejected) = M::check(state, event) {
        panic!("replayed record at line {line} fails its own precondition: {rejected}");
    }
}

#[cfg(test)]
mod tests;
