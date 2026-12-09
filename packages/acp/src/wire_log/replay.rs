//! The reader half of the wire tap — a captured log replayed into the item list
//! a live chat pane would hold.
//!
//! Two things make this more than a JSON scan. The writer elides any field over
//! its spill threshold, so the reader has to put the payloads back before the
//! mapper sees them — otherwise every long tool title, diff body and image is a
//! 96-byte preview with a marker glued on, and what gets rendered is the log
//! format rather than the conversation. And the strategy is selected the way
//! production selects it — from the program the log's own `initialize` reports
//! — so a capture exercises the same dialect a live pane would read it with.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Marker, marker_of, payload_sidecar_path};
use crate::adapter::adapter_for;
use crate::mapping;
use crate::model::ChatItem;
use crate::native_subagents::{NativeSubagentRouter, Routed};

/// Placeholder for a prompt whose content blocks carry no text (an
/// attachment-only turn), so the turn still anchors a user row.
const EMPTY_PROMPT: &str = "<prompt>";

/// Why a capture could not be replayed.
#[derive(Debug)]
pub enum ReplayError {
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    /// Parsed fine but held no `session/update` — not an ACP wire log, or a
    /// capture that never got past the handshake.
    NoUpdates { path: PathBuf },
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(f, "cannot read ACP wire log {}: {source}", path.display())
            }
            Self::NoUpdates { path } => write!(
                f,
                "no session/update lines in {} — not an ACP wire log?",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ReplayError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::NoUpdates { .. } => None,
        }
    }
}

/// A replayed capture, plus what the caller needs to describe it honestly.
#[derive(Debug, Default)]
pub struct Replay {
    /// The conversation, as a live pane's `items` would hold it.
    pub items: Vec<ChatItem>,
    /// Distinct *conversation* `sessionId`s in the capture. More than one means
    /// the file spans several sessions, which no single live pane ever holds at
    /// once — the caller should say so rather than present the concatenation as
    /// one. A native subagent's child sessions are excluded: they belong to the
    /// one conversation that spawned them, so counting them would report every
    /// subagent run as a multi-session file.
    pub sessions: usize,
    /// Elided fields restored from the sidecar.
    pub rehydrated: usize,
    /// Elided fields left as written, because the capture ran with payloads
    /// disabled or the sidecar is missing.
    pub unresolved: usize,
}

/// Replay the capture at `path`, restoring payloads from its sidecar.
///
/// `catalog_id` only decides the dialect when the log's own `initialize` did not
/// report a program daruda recognises; pass `""` to lean entirely on the log.
pub fn replay_log(path: &Path, catalog_id: &str) -> Result<Replay, ReplayError> {
    let log = std::fs::read_to_string(path).map_err(|source| ReplayError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    // A missing sidecar is not fatal: the protocol skeleton still replays, just
    // with previews where the fat fields were.
    let payloads = load_payloads(&payload_sidecar_path(path));
    let replay = replay_capture(&log, &payloads, catalog_id);
    if replay.items.is_empty() {
        return Err(ReplayError::NoUpdates {
            path: path.to_path_buf(),
        });
    }
    Ok(replay)
}

/// Read a payload sidecar into `id -> full text`. Absent or unreadable → empty.
fn load_payloads(path: &Path) -> HashMap<u64, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    text.lines()
        .filter_map(|line| {
            let record: Value = serde_json::from_str(line).ok()?;
            let id = record.get("id")?.as_u64()?;
            Some((id, record.get("text")?.as_str()?.to_owned()))
        })
        .collect()
}

/// The `agent_info.name` from the capture's `initialize` response, if it has
/// one. `None` for a capture whose handshake was not recorded.
fn reported_program(log: &str) -> Option<String> {
    log.lines().find_map(|line| {
        let value = parse_line(line)?;
        value
            .get("result")?
            .get("agentInfo")?
            .get("name")?
            .as_str()
            .map(str::to_owned)
    })
}

/// Each log line is `<ts> <direction> <json>`; the JSON starts at the first
/// brace. Adapter stderr and other noise simply does not parse.
fn parse_line(line: &str) -> Option<Value> {
    let brace = line.find('{')?;
    serde_json::from_str(&line[brace..]).ok()
}

/// The pure core: replay `log` with `payloads` already loaded.
fn replay_capture(log: &str, payloads: &HashMap<u64, String>, catalog_id: &str) -> Replay {
    let program = reported_program(log);
    let adapter = adapter_for(program.as_deref(), catalog_id);
    // The same routing the live connection does, so a capture of a native
    // subagent run replays into the same parent/child cards it drew live.
    let mut router = NativeSubagentRouter::new(adapter_for(program.as_deref(), catalog_id));
    let mut out = Replay::default();
    let mut sessions: Vec<String> = Vec::new();

    for line in log.lines() {
        let Some(mut value) = parse_line(line) else {
            continue;
        };
        rehydrate(&mut value, payloads, &mut out);

        if let Some(id) = value.pointer("/params/sessionId").and_then(Value::as_str)
            && !sessions.iter().any(|seen| seen == id)
        {
            sessions.push(id.to_owned());
        }

        match value.get("method").and_then(Value::as_str) {
            Some("session/prompt") => {
                // A prompt closes the previous turn, exactly as sending one
                // does in a live pane — and a turn can end with a tool still
                // in flight, so both halves of the live pane's settle run.
                settle(&mut out.items);
                out.items.push(ChatItem::UserText(prompt_text(&value)));
            }
            Some("session/update") => {
                let Some(update) = value.pointer("/params/update") else {
                    continue;
                };
                let session = value
                    .pointer("/params/sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let updates = match router.route(session, update) {
                    Routed::Standard(su) => vec![*su],
                    Routed::Normalized(us) => us,
                    // A capture is read after the fact; there is no one to
                    // notice to, and a kind this build cannot map has nothing
                    // to contribute to the item list.
                    Routed::Unknown { .. } => Vec::new(),
                };
                for su in updates {
                    if mapping::apply_compaction_update(&mut out.items, session, &su).is_none() {
                        mapping::apply_update_with(&mut out.items, &su, adapter.as_ref());
                    }
                }
            }
            _ => {}
        }
    }
    settle(&mut out.items);
    out.sessions = sessions.iter().filter(|id| !router.is_child(id)).count();
    out
}

/// End a turn the way a live pane does. A capture can stop mid-tool — the user
/// pressed Stop, or the turn errored — and a tool left `Pending` would render as
/// a spinner nothing will ever resolve. Mirrors `AgentChatView::settle_items`.
fn settle(items: &mut [ChatItem]) {
    mapping::finalize_streaming(items);
    mapping::cancel_pending_tools(items);
}

/// The user's prompt as typed — every `text` block joined. Non-text blocks
/// (images, resource links) carry no prose and are skipped.
fn prompt_text(value: &Value) -> String {
    let blocks = value
        .pointer("/params/prompt")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    if blocks.is_empty() {
        return EMPTY_PROMPT.to_owned();
    }
    blocks
}

/// Put spilled payloads back, in place. The inverse of the writer's elision
/// walk: every string that ends in a marker is restored from `payloads`, and one
/// that cannot be resolved is left exactly as written.
fn rehydrate(value: &mut Value, payloads: &HashMap<u64, String>, stats: &mut Replay) {
    match value {
        Value::String(text) => {
            let Some(marker) = marker_of(text) else {
                return;
            };
            match marker {
                Marker::Recorded(id) => match payloads.get(&id) {
                    Some(full) => {
                        text.clear();
                        text.push_str(full);
                        stats.rehydrated += 1;
                    }
                    None => stats.unresolved += 1,
                },
                Marker::Dropped => stats.unresolved += 1,
            }
        }
        Value::Array(items) => {
            for item in items {
                rehydrate(item, payloads, stats);
            }
        }
        Value::Object(fields) => {
            for (_, field) in fields.iter_mut() {
                rehydrate(field, payloads, stats);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
