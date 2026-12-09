use super::*;
use crate::wire_log::{UNRECORDED_ID, payload_marker};

fn text_update(text: &str) -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": "s1",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": text},
            },
        },
    })
    .to_string()
}

fn assistant_text(items: &[ChatItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|it| match it {
            ChatItem::AssistantText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_spilled_field_comes_back_whole() {
    // The round trip that matters: what the writer elided is what the
    // reader restores, so the mapper sees the original conversation.
    let full = "x".repeat(4096);
    let elided = format!("preview…{}", payload_marker("7", full.len()));
    let log = format!("123 <- stdout {}", text_update(&elided));
    let payloads = HashMap::from([(7, full.clone())]);

    let replay = replay_capture(&log, &payloads, "");

    assert_eq!(assistant_text(&replay.items), vec![full]);
    assert_eq!(replay.rehydrated, 1);
    assert_eq!(replay.unresolved, 0);
}

#[test]
fn a_marker_with_no_sidecar_record_is_left_as_written() {
    // Better a visible marker than silently passing a truncated preview off
    // as the full text.
    let elided = format!("preview…{}", payload_marker("7", 4096));
    let log = format!("123 <- stdout {}", text_update(&elided));

    let replay = replay_capture(&log, &HashMap::new(), "");

    assert_eq!(assistant_text(&replay.items), vec![elided]);
    assert_eq!(replay.rehydrated, 0);
    assert_eq!(replay.unresolved, 1);
}

#[test]
fn a_capture_taken_with_payloads_disabled_counts_as_unresolved() {
    let elided = format!("preview…{}", payload_marker(UNRECORDED_ID, 4096));
    let log = format!("123 <- stdout {}", text_update(&elided));

    let replay = replay_capture(&log, &HashMap::new(), "");

    assert_eq!(assistant_text(&replay.items), vec![elided]);
    assert_eq!(replay.unresolved, 1);
}

#[test]
fn unelided_text_is_untouched_and_uncounted() {
    let log = format!("123 <- stdout {}", text_update("a short title"));

    let replay = replay_capture(&log, &HashMap::new(), "");

    assert_eq!(assistant_text(&replay.items), vec!["a short title"]);
    assert_eq!((replay.rehydrated, replay.unresolved), (0, 0));
}

#[test]
fn a_prompt_becomes_the_users_own_words() {
    let prompt = serde_json::json!({
        "method": "session/prompt",
        "params": {
            "sessionId": "s1",
            "prompt": [{"type": "text", "text": "why is the chip hidden"}],
        },
    });
    let log = format!("123 -> stdin {prompt}\n124 <- stdout {}", text_update("ok"));

    let replay = replay_capture(&log, &HashMap::new(), "");

    assert_eq!(
        replay.items.first(),
        Some(&ChatItem::UserText("why is the chip hidden".into()))
    );
}

#[test]
fn a_prompt_with_no_prose_still_anchors_a_turn() {
    let prompt = serde_json::json!({
        "method": "session/prompt",
        "params": {"sessionId": "s1", "prompt": [{"type": "image", "data": "AAAA"}]},
    });
    let log = format!("123 -> stdin {prompt}");

    let replay = replay_capture(&log, &HashMap::new(), "");

    assert_eq!(
        replay.items,
        vec![ChatItem::UserText(EMPTY_PROMPT.into())],
        "an attachment-only turn keeps its user row"
    );
}

#[test]
fn several_sessions_in_one_capture_are_reported() {
    // A tap appends every session of a process run to one file, so a
    // capture can hold more than one. The caller has to be able to say so.
    let log = format!(
        "1 <- stdout {}\n2 <- stdout {}",
        text_update("first"),
        text_update("second").replace("\"s1\"", "\"s2\""),
    );

    let replay = replay_capture(&log, &HashMap::new(), "");

    assert_eq!(replay.sessions, 2);
}

#[test]
fn noise_lines_are_skipped() {
    let log = format!(
        "1 !! stderr some adapter warning\n\n2 <- stdout {}",
        text_update("kept")
    );

    let replay = replay_capture(&log, &HashMap::new(), "");

    assert_eq!(assistant_text(&replay.items), vec!["kept"]);
}

#[test]
fn the_dialect_follows_what_the_capture_reports() {
    // `initialize` naming codex must win over an empty catalog id, the same
    // way it does for a live session.
    let init = serde_json::json!({
        "id": 0,
        "result": {"agentInfo": {"name": "@agentclientprotocol/codex-acp"}},
    });
    let log = format!("1 <- stdout {init}");
    assert_eq!(
        reported_program(&log).as_deref(),
        Some("@agentclientprotocol/codex-acp")
    );
}

#[test]
fn a_tool_still_running_when_the_turn_ends_is_cancelled() {
    // A capture can stop mid-tool. Without settling it, the replayed pane
    // shows a spinner that nothing will ever resolve.
    let start = serde_json::json!({
        "method": "session/update",
        "params": {"sessionId": "s1", "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": "t1",
            "title": "git status",
            "status": "in_progress",
        }},
    });
    let log = format!("1 <- stdout {start}");

    let replay = replay_capture(&log, &HashMap::new(), "");

    let [ChatItem::ToolCall(tc)] = &replay.items[..] else {
        panic!("one tool call, got {:?}", replay.items.len());
    };
    assert_eq!(tc.status, crate::model::ToolStatusView::Cancelled);
}

#[test]
fn a_native_subagent_capture_replays_as_one_card_with_its_children() {
    // The child's tool calls arrive under the *child's* sessionId and would
    // be dropped by a plain typed parse — `subagent_spawned` has no variant
    // in this schema version.
    let lines = [
        serde_json::json!({
            "method": "session/update",
            "params": {"sessionId": "root", "update": {
                "sessionUpdate": "subagent_spawned",
                "subagentSessionId": "kid",
                "name": "Lorentz",
                "task": "Probe the UI",
            }},
        }),
        serde_json::json!({
            "method": "session/update",
            "params": {"sessionId": "kid", "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c1",
                "title": "Read main.rs",
                "status": "completed",
            }},
        }),
        serde_json::json!({
            "method": "session/update",
            "params": {"sessionId": "root", "update": {
                "sessionUpdate": "subagent_state_update",
                "subagentSessionId": "kid",
                "state": "completed",
            }},
        }),
    ];
    let log = lines
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{i} <- stdout {v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let replay = replay_capture(&log, &HashMap::new(), "");

    let [ChatItem::ToolCall(parent), ChatItem::ToolCall(child)] = &replay.items[..] else {
        panic!("a launch and its one child, got {:?}", replay.items);
    };
    assert!(parent.is_subagent_launch(), "the launch card is a launch");
    assert_eq!(parent.subagent_type(), Some("Lorentz"));
    assert_eq!(parent.status, crate::model::ToolStatusView::Completed);
    assert_eq!(
        child.parent_tool_id.as_deref(),
        Some(parent.id.as_str()),
        "the child renders inside its launch, not as a top-level row"
    );
    assert_eq!(
        replay.sessions, 1,
        "a subagent's child session is not a second conversation"
    );
}

#[test]
fn a_corrupt_sidecar_line_costs_only_its_own_payload() {
    // The sidecar is appended to while a session runs, so its tail can be a
    // half-written line. One bad record must not take the good ones with it.
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("acp-wire.log");
    let full = "y".repeat(4096);
    let good = format!("preview…{}", payload_marker("1", full.len()));
    let orphan = format!("preview…{}", payload_marker("2", 99));
    std::fs::write(
        &path,
        format!(
            "1 <- stdout {}\n2 <- stdout {}",
            text_update(&good),
            text_update(&orphan)
        ),
    )
    .expect("write log");
    std::fs::write(
        path.with_extension("payload.jsonl"),
        format!(
            "{}\n{{ not json\n{{\"id\": 2}}\n",
            serde_json::json!({"id": 1, "text": full})
        ),
    )
    .expect("write sidecar");

    let replay = replay_log(&path, "").expect("replayable");

    // Adjacent chunks of one message merge, so both fields land in one item.
    let [text] = &assistant_text(&replay.items)[..] else {
        panic!("one merged message, got {:?}", replay.items.len());
    };
    assert!(text.starts_with(&full), "the readable payload landed whole");
    assert!(
        text.ends_with(&orphan),
        "the field whose record is unreadable stayed exactly as written"
    );
    assert_eq!((replay.rehydrated, replay.unresolved), (1, 1));
}

#[test]
fn a_log_with_no_updates_is_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("acp-wire.log");
    std::fs::write(&path, "1 !! stderr nothing useful here\n").expect("write");

    let err = replay_log(&path, "").expect_err("no updates");

    assert!(matches!(err, ReplayError::NoUpdates { .. }), "got {err:?}");
}

#[test]
fn compaction_replay_preserves_positions_patches_and_child_identity() {
    let updates = [
        (
            "root",
            serde_json::json!({"sessionUpdate":"agent_message_chunk", "content":{"type":"text", "text":"before"}}),
        ),
        (
            "root",
            serde_json::json!({"sessionUpdate":"compaction_summary_chunk", "compactionId":"same", "content":{"type":"text", "text":"retained"}}),
        ),
        (
            "root",
            serde_json::json!({"sessionUpdate":"agent_message_chunk", "content":{"type":"text", "text":"after"}}),
        ),
        (
            "root",
            serde_json::json!({"sessionUpdate":"subagent_spawned", "subagentSessionId":"child"}),
        ),
        (
            "child",
            serde_json::json!({"sessionUpdate":"compaction_update", "compactionId":"same", "status":"failed", "error":"child detail"}),
        ),
        (
            "root",
            serde_json::json!({"sessionUpdate":"compaction_update", "compactionId":"same", "status":"completed"}),
        ),
        (
            "root",
            serde_json::json!({"sessionUpdate":"compaction_summary_chunk", "compactionId":"same", "content":{"type":"text", "text":" tail"}}),
        ),
    ];
    let log = updates.into_iter().map(|(session, update)| {
            serde_json::json!({"method":"session/update", "params":{"sessionId":session, "update":update}}).to_string()
        }).collect::<Vec<_>>().join("\n");
    let replay = replay_capture(&log, &HashMap::new(), "");
    assert_eq!(assistant_text(&replay.items), vec!["before", "after"]);
    let ChatItem::Compaction(root) = &replay.items[1] else {
        panic!("anchored compaction")
    };
    assert_eq!(root.status, crate::CompactionStatusView::Completed);
    assert!(
        matches!(&root.summary[..], [crate::ToolOutputBlock::Text { text, .. }] if text == "retained tail")
    );
    let ChatItem::Compaction(child) = replay.items.last().unwrap() else {
        panic!("child")
    };
    assert_eq!(child.session_id, "child");
    assert_eq!(child.error.as_deref(), Some("child detail"));
    assert_eq!(replay.sessions, 1);
}

#[test]
fn a_missing_log_reports_the_path() {
    let err = replay_log(Path::new("/nonexistent/acp-wire.log"), "").expect_err("missing");

    assert!(matches!(err, ReplayError::Read { .. }), "got {err:?}");
    assert!(err.to_string().contains("acp-wire.log"));
}
