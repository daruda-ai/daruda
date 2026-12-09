use super::*;

fn recipient() -> RemoteRecipient {
    RemoteRecipient {
        user_id: "U1".into(),
        conversation_id: "D1".into(),
        scope_id: "T1".into(),
        conversation_kind: daruda_config::remote::ConversationKind::Unknown,
    }
}

/// The pane's name leads, in bold, so a thread list and a notification
/// tell panes apart before they tell their states.
#[test]
fn a_root_names_its_pane_first_and_its_status_below() {
    let titled = RootView {
        title: "my_project · Claude",
        subject: None,
        separator: " — ",
        status: None,
        stop: None,
    };
    let payload = root_payload(&recipient(), &titled);
    assert_eq!(payload["channel"], "D1");
    assert_eq!(payload["text"], "my_project · Claude");
    assert!(payload.get("thread_ts").is_none());
    let elements = &payload["blocks"][0]["elements"][0]["elements"];
    assert_eq!(
        elements,
        &json!([{"type": "text", "text": "my_project · Claude", "style": {"bold": true}}]),
        "no status yet"
    );

    let working = RootView {
        title: "my_project · Claude",
        subject: Some("Fix the login bug"),
        separator: " — ",
        status: Some(("hourglass_flowing_sand", "Working since 2:05 PM")),
        stop: Some(("Stop", "thr:abc")),
    };
    let payload = root_payload(&recipient(), &working);
    assert_eq!(
        payload["text"],
        "my_project · Claude — Fix the login bug — Working since 2:05 PM"
    );
    let elements = &payload["blocks"][0]["elements"][0]["elements"];
    assert_eq!(elements[0]["text"], "my_project · Claude");
    assert_eq!(elements[0]["style"]["bold"], true);
    assert_eq!(elements[1]["text"], "\nFix the login bug");
    assert_eq!(elements[2]["text"], "\n");
    assert_eq!(
        elements[3],
        json!({"type": "emoji", "name": "hourglass_flowing_sand"})
    );
    assert_eq!(elements[4]["text"], " Working since 2:05 PM");
    let button = &payload["blocks"][1]["elements"][0];
    assert_eq!(button["value"], "thr:abc");
    assert_eq!(button["text"]["text"], "Stop");
    assert_eq!(
        root_payload(&recipient(), &titled)["blocks"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "no button without work to stop"
    );
}

/// Only a missing message lets a thread go; a refusal of the edit keeps
/// the thread routable, and passing trouble is retried.
#[test]
fn a_root_update_failure_is_classified_by_what_it_says_of_the_root() {
    use super::super::http::Failure;
    let error = |code: &str| Ok(json!({"ok": false, "error": code}));
    let cases = [
        (Ok(json!({"ok": true})), "ok"),
        (error("message_not_found"), "missing"),
        (error("channel_not_found"), "missing"),
        (error("invalid_auth"), "refused"),
        (error("missing_scope"), "refused"),
        (error("invalid_blocks"), "refused"),
        (error("ratelimited"), "transient"),
        (Ok(json!({"ok": false})), "transient"),
        (Err(Failure::Status(503)), "transient"),
        (Err(Failure::Status(403)), "refused"),
    ];
    for (response, want) in cases {
        let shown = format!("{response:?}");
        let got = match root_result(response) {
            Ok(()) => "ok",
            Err(RootFailure::Missing(_)) => "missing",
            Err(RootFailure::Refused(_)) => "refused",
            Err(RootFailure::Transient(_)) => "transient",
        };
        assert_eq!(got, want, "{shown}");
    }
}

#[test]
fn a_reply_carries_its_root_and_surfaces_only_when_asked() {
    let reply = |broadcast| {
        Some(Reply {
            root: "1.2",
            broadcast,
        })
    };
    let quiet = post_payload(&recipient(), "done", Vec::new(), reply(false));
    assert_eq!(quiet["thread_ts"], "1.2");
    assert!(quiet.get("reply_broadcast").is_none());
    let surfaced = post_payload(&recipient(), "done", Vec::new(), reply(true));
    assert_eq!(surfaced["reply_broadcast"], true);
    let top = post_payload(&recipient(), "done", Vec::new(), None);
    assert!(top.get("thread_ts").is_none() && top.get("reply_broadcast").is_none());
}
