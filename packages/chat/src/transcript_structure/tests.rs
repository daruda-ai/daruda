use super::*;

fn asst(streaming: bool) -> ChatItem {
    ChatItem::AssistantText {
        text: "a".to_owned(),
        streaming,
        message_id: None,
        phase: Default::default(),
    }
}

fn tool(id: &str, parent: Option<&str>, live: bool) -> ChatItem {
    ChatItem::ToolCall(daruda_acp::ToolCallItem {
        id: id.to_owned(),
        title: "t".to_owned(),
        kind: daruda_acp::ToolKindView::Edit,
        tool_name: None,
        status: if live {
            daruda_acp::ToolStatusView::InProgress
        } else {
            daruda_acp::ToolStatusView::Completed
        },
        diffs: Vec::new(),
        output: Vec::new(),
        raw_input: None,
        locations: Vec::new(),
        parent_tool_id: parent.map(str::to_owned),
        exit: None,
    })
}

/// Both terminators, and the empty run a prompt with no reply yields.
#[test]
fn a_response_run_ends_at_the_next_prompt_or_the_marker() {
    let items = [
        ChatItem::UserText("q".to_owned()),
        asst(false),
        ChatItem::Interrupted,
        asst(false),
        ChatItem::UserText("q2".to_owned()),
        asst(false),
    ];
    assert_eq!(response_run(&items, 1), 1..2, "the marker closes the run");
    assert_eq!(response_run(&items, 3), 3..4, "the next prompt closes it");
    assert_eq!(response_run(&items, 5), 5..6);
    assert_eq!(response_run(&items, 6), 6..6, "nothing follows the prompt");
    assert_eq!(response_run(&items, 99), 6..6, "past the end is empty");
}

/// A nested child is spanned but never counted; a child whose declared
/// parent `items` never carried is a member like any other call, because
/// presence is what decides row ownership.
#[test]
fn a_tool_run_spans_a_nested_child_but_never_counts_it() {
    let items = [
        tool("a", None, false),
        tool("b", None, false),
        tool("c", Some("a"), false),
        tool("d", None, false),
    ];
    let h = ToolHierarchy::build(&items);
    let s = TranscriptStructure::new(&items, &h);
    assert_eq!(s.tool_run(0, items.len()), 0..4);
    assert_eq!(
        s.group_calls(0..4).collect::<Vec<_>>(),
        [0, 1, 3],
        "c owns no row"
    );
    assert_eq!(
        s.top_level_tool_runs(0..items.len()),
        1,
        "a,b,d are one run"
    );

    let orphans = [tool("a", None, false), tool("b", Some("gone"), false)];
    let h = ToolHierarchy::build(&orphans);
    let s = TranscriptStructure::new(&orphans, &h);
    assert_eq!(s.tool_run(0, orphans.len()), 0..2, "an orphan stays in");
    assert_eq!(s.group_calls(0..2).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(s.top_level_tool_runs(0..orphans.len()), 1);
}

/// The other item the row walk passes over: a streaming chunk with nothing
/// in it yet.
#[test]
fn an_empty_streaming_chunk_does_not_split_a_tool_run() {
    let items = [
        tool("a", None, false),
        ChatItem::AssistantText {
            text: String::new(),
            streaming: true,
            message_id: None,
            phase: Default::default(),
        },
        tool("b", None, false),
    ];
    let h = ToolHierarchy::build(&items);
    let s = TranscriptStructure::new(&items, &h);
    assert_eq!(s.tool_run(0, items.len()), 0..3);
    assert_eq!(s.top_level_tool_runs(0..items.len()), 1);
}

fn think(text: &str) -> ChatItem {
    ChatItem::Thinking {
        text: text.to_owned(),
        streaming: false,
        message_id: None,
    }
}

/// `U T U`, the shape agents narrate calls in, is one run holding both
/// calls.
#[test]
fn a_thought_after_a_call_continues_the_run() {
    let items = [tool("a", None, false), think("why"), tool("b", None, false)];
    let h = ToolHierarchy::build(&items);
    let s = TranscriptStructure::new(&items, &h);
    assert_eq!(s.tool_run(0, items.len()), 0..3);
    assert_eq!(s.group_calls(0..3).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(s.group_thoughts(0..3).collect::<Vec<_>>(), [1]);
    assert_eq!(s.group_members(0..3).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(s.top_level_tool_runs(0..items.len()), 1);
}

/// A trailing thought joins the run it follows, so the next call landing
/// never moves its row. A thought before the first call is not a member,
/// and prose ends the run.
#[test]
fn a_thought_joins_only_a_run_already_under_way() {
    let trailing = [tool("a", None, false), think("next")];
    let h = ToolHierarchy::build(&trailing);
    let s = TranscriptStructure::new(&trailing, &h);
    assert_eq!(s.tool_run(0, trailing.len()), 0..2);

    let leading = [think("plan"), tool("a", None, false)];
    let h = ToolHierarchy::build(&leading);
    let s = TranscriptStructure::new(&leading, &h);
    assert!(
        !s.top_level_tool(0),
        "a run starts at a call, never a thought"
    );
    assert_eq!(s.tool_run(1, leading.len()), 1..2);

    let prose = [
        tool("a", None, false),
        think("t"),
        asst(false),
        tool("b", None, false),
    ];
    let h = ToolHierarchy::build(&prose);
    let s = TranscriptStructure::new(&prose, &h);
    assert_eq!(s.tool_run(0, prose.len()), 0..2, "prose ends the run");
    assert_eq!(s.top_level_tool_runs(0..prose.len()), 2);
}

/// A standalone call ends the run before it and is in none; the calls
/// after it start another. A nested one is not a row, so it splits nothing.
#[test]
fn a_standalone_call_splits_the_run_it_lands_in() {
    let items = [
        tool("a", None, false),
        tool("q", None, false),
        tool("b", None, false),
    ];
    let h = ToolHierarchy::build(&items);
    let ids = HashSet::from(["q".to_owned()]);
    let s = TranscriptStructure::new(&items, &h).with_standalone(&ids);
    assert_eq!(s.tool_run(0, items.len()), 0..1);
    assert!(s.stands_alone(1) && !s.grouped_tool(1));
    assert_eq!(s.tool_run(2, items.len()), 2..3);
    assert_eq!(s.top_level_tool_runs(0..items.len()), 2);

    let nested = [
        tool("a", None, false),
        tool("q", Some("a"), false),
        tool("b", None, false),
    ];
    let h = ToolHierarchy::build(&nested);
    let s = TranscriptStructure::new(&nested, &h).with_standalone(&ids);
    assert!(!s.stands_alone(1));
    assert_eq!(s.tool_run(0, nested.len()), 0..3);
}

/// A range holding a live call reads active; the same range without one
/// does not, and neither does an out-of-range one.
#[test]
fn run_active_reads_the_range_it_is_given() {
    let items = [asst(false), tool("a", None, true), asst(false)];
    assert!(run_active(&items, 0..3));
    assert!(!run_active(&items, 2..3));
    assert!(!run_active(&items, 0..99), "a stale range reads settled");
}
