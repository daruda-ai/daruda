use super::*;

/// A turn that has already reported, built through the transition rather
/// than by naming the private state — which is the point of sealing it.
fn already_answered(message_id: Option<&str>) -> PhoneTurn {
    let mut turn = PhoneTurn::start(std::time::Instant::now(), 0);
    assert!(turn.answer(message_id.map(str::to_string)));
    turn
}

fn tool_call(title: &str) -> ChatItem {
    use daruda_acp::{ToolCallItem, ToolKindView, ToolStatusView};
    ChatItem::ToolCall(ToolCallItem {
        id: "tool-1".to_string(),
        title: title.to_string(),
        kind: ToolKindView::Edit,
        tool_name: None,
        status: ToolStatusView::InProgress,
        diffs: Vec::new(),
        output: Vec::new(),
        raw_input: None,
        locations: Vec::new(),
        parent_tool_id: None,
        exit: None,
    })
}

fn assistant_text(text: &str, streaming: bool) -> ChatItem {
    ChatItem::AssistantText {
        text: text.to_string(),
        streaming,
        message_id: None,
        phase: Default::default(),
    }
}

fn thinking(text: &str) -> ChatItem {
    ChatItem::Thinking {
        text: text.to_string(),
        streaming: false,
        message_id: None,
    }
}

#[test]
fn completion_only_never_resolves_a_first_response_or_fallback() {
    let started = std::time::Instant::now();
    let mut turn = PhoneTurn::with_mode(PhoneTurnMode::CompletionOnly, started, 1);
    assert!(!turn.is_waiting());
    assert!(!turn.is_overdue(started + std::time::Duration::from_secs(120), 60));
    assert_eq!(
        turn.take_first_response(&[tool_call("tool"), assistant_text("reply", false)]),
        None
    );
    assert!(!turn.answer(None));
    assert_eq!(turn.items_anchor(), 1);
    assert!(!turn.already_sent(Some("answer")));
}

#[test]
fn first_response_covers_text_tool_anchor_and_ignored_items() {
    let mut turn = PhoneTurn::start(std::time::Instant::now(), 0);
    let items = vec![thinking("pondering"), assistant_text("partial", true)];
    assert_eq!(turn.take_first_response(&items), None);

    let mut turn = PhoneTurn::start(std::time::Instant::now(), 0);
    let items = vec![thinking("hmm"), assistant_text("done", false)];
    assert_eq!(
        turn.take_first_response(&items),
        Some(FirstResponseOutcome::Text {
            text: "done".to_string(),
            message_id: None,
        })
    );

    let mut turn = PhoneTurn::start(std::time::Instant::now(), 0);
    let items = vec![thinking("hmm"), tool_call("Write /tmp/x.rs")];
    assert_eq!(
        turn.take_first_response(&items),
        Some(FirstResponseOutcome::Tool {
            tool_title: Some("Write /tmp/x.rs".to_string())
        })
    );

    // A prior turn's completed AssistantText, present *before* the watch's
    // anchor point, must not be mistaken for this turn's first response.
    let items = vec![assistant_text("previous turn's answer", false)];
    let mut turn = PhoneTurn::start(std::time::Instant::now(), items.len());
    assert_eq!(turn.take_first_response(&items), None);
}

/// Resolving is also recording, so the same items resolve exactly once.
/// Separating the two is what let every later event re-send one response.
#[test]
fn taking_a_first_response_records_it_so_the_next_take_finds_nothing() {
    let mut turn = PhoneTurn::start(std::time::Instant::now(), 0);
    let items = vec![assistant_text("done", false)];
    assert!(turn.take_first_response(&items).is_some());
    assert_eq!(
        turn.take_first_response(&items),
        None,
        "a second take on the same turn reports nothing"
    );
    assert!(!turn.is_waiting(), "the take is what answered it");
}

/// The ledger's whole reason to exist: two relays report one turn, and this
/// is where they agree. Identity, not text — the completion reports the last
/// message and the question is whether that is the one already sent.
#[test]
fn already_sent_answers_only_for_the_very_message_that_went_out() {
    let waiting = PhoneTurn::start(std::time::Instant::now(), 0);
    assert!(
        !waiting.already_sent(Some("m1")),
        "nothing has gone out yet"
    );

    let answered = already_answered(Some("m1"));
    assert!(answered.already_sent(Some("m1")), "the same message");
    assert!(
        !answered.already_sent(Some("m2")),
        "a later message in the same turn is news"
    );
    assert!(
        !answered.already_sent(None),
        "an unnamed message cannot be matched, so it is reported"
    );

    // A tool ack, the fixed fallback ack, or an agent that omits ids: no agent
    // text reached the phone, so the completion still owes one.
    let acked_without_text = already_answered(None);
    assert!(!acked_without_text.already_sent(Some("m1")));
    assert!(!acked_without_text.already_sent(None));
}

/// A turn already answered is not waiting, so neither pump can ack it twice.
#[test]
fn an_answered_turn_resolves_nothing_and_is_never_overdue() {
    let mut answered = already_answered(Some("m1"));
    assert_eq!(
        answered.take_first_response(&[assistant_text("more", false)]),
        None
    );
    assert!(!answered.is_overdue(std::time::Instant::now(), 0));
}

#[test]
fn is_overdue_boundary_at_exactly_the_timeout() {
    let started = std::time::Instant::now();
    let turn = PhoneTurn::start(started, 0);
    assert!(!turn.is_overdue(started + std::time::Duration::from_secs(59), 60));
    assert!(turn.is_overdue(started + std::time::Duration::from_secs(60), 60));
}

/// A message can carry no text at all — `daruda_acp` collapses a content block
/// it cannot render to an empty string. Such a message must not become the
/// reply the turn reports, or a notification arrives with nothing in it.
#[test]
fn a_reply_with_no_text_does_not_resolve_the_turn() {
    let turn = PhoneTurn::start(std::time::Instant::now(), 0);
    let items = [assistant_text("", false)];
    assert!(turn.first_response(&items).is_none());

    let items = [
        assistant_text("", false),
        assistant_text("real answer", false),
    ];
    assert_eq!(
        turn.first_response(&items),
        Some(FirstResponseOutcome::Text {
            text: "real answer".to_string(),
            message_id: None,
        }),
        "the turn waits for a message that has something to say"
    );
}
