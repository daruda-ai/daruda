use super::*;
use daruda_config::remote::{ChannelKind, ConversationKind};

fn chat(id: &str) -> RemoteRecipient {
    RemoteRecipient {
        user_id: id.into(),
        conversation_id: id.into(),
        scope_id: String::new(),
        conversation_kind: ConversationKind::Unknown,
    }
}

fn credentials() -> Credentials {
    Credentials {
        bot: "123:token".into(),
        app: None,
    }
}

fn keyboard() -> InlineKeyboard {
    InlineKeyboard {
        rows: vec![vec![("Allow".into(), "token".into())]],
    }
}

#[test]
fn plain_body_uses_the_tail_text_verbatim_for_either_variant() {
    assert_eq!(
        plain_body("title", &MessageTail::Plain("file: a_b.txt".to_string())),
        "title\nfile: a_b.txt"
    );
    assert_eq!(
        plain_body("title", &MessageTail::Markdown("**bold**".to_string())),
        "title\n**bold**"
    );
}

#[test]
fn html_body_escapes_a_plain_tail_but_never_markdown_parses_it() {
    // The regression this guards: a raw_input summary or pane title
    // containing incidental markdown-special characters (a file path
    // with underscores, a shell glob) must render as literal text, not
    // get reformatted as CommonMark emphasis.
    let out = html_body(
        "Deploy: rm -rf *.log",
        &MessageTail::Plain("file: my_file_name.txt".to_string()),
    );
    assert_eq!(out, "Deploy: rm -rf *.log\nfile: my_file_name.txt");
    assert!(
        !out.contains("<i>"),
        "plain tail must not gain emphasis tags"
    );
}

#[test]
fn html_body_markdown_parses_only_the_markdown_tail() {
    let out = html_body(
        "project\nagent",
        &MessageTail::Markdown("**bold** and `code`".to_string()),
    );
    assert_eq!(out, "project\nagent\n<b>bold</b> and <code>code</code>");
}

#[test]
fn html_body_escapes_html_special_chars_in_the_header() {
    let out = html_body("A & B <panel>", &MessageTail::Plain("ok".to_string()));
    assert_eq!(out, "A &amp; B &lt;panel&gt;\nok");
}

/// A reply or notice carries no header, and starts with its own text rather
/// than an empty line.
#[test]
fn a_message_without_a_header_is_its_tail_alone() {
    let tail = MessageTail::Plain("a < b".into());
    assert_eq!(plain_body("", &tail), "a < b");
    assert_eq!(html_body("", &tail), "a &lt; b");
}

/// What one scripted post answers.
type Posted = std::result::Result<i64, client::ClientError>;

/// Each call `post_formatted` makes, as its text and parse mode, answered
/// from `replies` in order.
fn posted_with(replies: Vec<Posted>) -> (Posted, Vec<(String, Option<String>)>) {
    let mut replies = replies.into_iter();
    let mut calls = Vec::new();
    let result = post_formatted(
        "header",
        &MessageTail::Markdown("**tail**".into()),
        Some(keyboard()),
        |text, parse_mode, keyboard| {
            assert!(keyboard.is_some(), "every attempt carries the buttons");
            calls.push((text.to_owned(), parse_mode.map(str::to_owned)));
            replies.next().expect("no call beyond the scripted replies")
        },
    );
    (result, calls)
}

/// Telegram refusing the HTML markup is the one failure known to have posted
/// nothing, so the plain-text copy is the message's only copy.
#[test]
fn html_telegram_refused_is_resent_as_plain_text() {
    let refused = client::ClientError::Api {
        code: 400,
        description:
            "Bad Request: can't parse entities: Unsupported start tag \"x\" at byte offset 7".into(),
    };
    let (result, calls) = posted_with(vec![Err(refused), Ok(9)]);
    assert_eq!(result.ok(), Some(9));
    assert_eq!(
        calls,
        [
            ("header\n<b>tail</b>".to_owned(), Some("HTML".to_owned())),
            ("header\n**tail**".to_owned(), None),
        ]
    );
}

/// A failure that may have posted the message must not post it again: a
/// second copy would offer the same buttons, and only one copy is edited.
#[test]
fn html_that_may_have_landed_is_not_resent_as_plain_text() {
    for error in [
        client::ClientError::Transport("timed out".into()),
        client::ClientError::Api {
            code: 502,
            description: "Bad Gateway".into(),
        },
        client::ClientError::Api {
            code: 400,
            description: "Bad Request: chat not found".into(),
        },
    ] {
        let (result, calls) = posted_with(vec![Err(error)]);
        assert!(result.is_err());
        assert_eq!(calls.len(), 1);
    }
}

/// A send is one message: its id is recorded with the plain text it shows,
/// which a settling edit keeps, and whether it carries buttons.
#[test]
fn a_send_records_its_one_part() {
    let mut parts = Vec::new();
    let ids = crate::remote_channel::transport::send_recording(
        ChannelKind::Telegram,
        &credentials(),
        &chat("42"),
        PreparedPing {
            header: "project".into(),
            tail: MessageTail::Markdown("**done**".into()),
            keyboard: Some(keyboard()),
        },
        |part| parts.push(part),
    )
    .unwrap();
    assert_eq!(ids.len(), 1);
    assert_eq!(
        parts,
        [SentPart {
            id: ids[0].clone(),
            text: "project\n**done**".into(),
            buttons: true,
        }]
    );
}

#[test]
fn a_recipient_without_a_numeric_chat_is_refused_before_any_call() {
    let sent = crate::remote_channel::transport::send(
        ChannelKind::Telegram,
        &credentials(),
        &chat("not-a-chat"),
        Message::plain("hi".into(), None),
    );
    assert!(sent.is_err());
    for (recipient, message_id) in [(chat("not-a-chat"), "7"), (chat("42"), "seven")] {
        assert!(matches!(
            crate::remote_channel::transport::edit(
                ChannelKind::Telegram,
                &credentials(),
                &recipient,
                message_id,
                "Allow?",
                "Allowed",
            ),
            Err(EditFailure::Gone(_))
        ));
    }
    assert!(
        crate::remote_channel::transport::edit(
            ChannelKind::Telegram,
            &credentials(),
            &chat("42"),
            "7",
            "Allow?",
            "Allowed",
        )
        .is_ok()
    );
}

/// Telegram answers a tap apart from the conversation, so the label owed is
/// paid there; the others still owe it as a message.
#[test]
fn only_telegram_answers_a_tap_on_its_receipt() {
    for (kind, answered) in [
        (ChannelKind::Telegram, true),
        (ChannelKind::Slack, false),
        (ChannelKind::Discord, false),
    ] {
        assert_eq!(
            crate::remote_channel::transport::answer_tap(kind, &credentials(), "cb-1", "Allowed")
                .unwrap(),
            answered,
            "{kind:?}"
        );
    }
}
