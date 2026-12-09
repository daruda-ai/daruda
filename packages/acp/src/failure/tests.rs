use super::*;

#[test]
fn preparation_remedies_distinguish_transient_and_permanent_failures() {
    use crate::preparation::PreparationKind;
    for kind in [
        PreparationKind::Network,
        PreparationKind::Timeout,
        PreparationKind::Io,
    ] {
        assert_eq!(
            AcpFailure::AdapterInstall {
                kind,
                message: "detail".into()
            }
            .remedy(),
            Remedy::Retry
        );
    }
    for kind in [
        PreparationKind::Canceled,
        PreparationKind::Configuration,
        PreparationKind::Integrity,
        PreparationKind::InvalidPackage,
        PreparationKind::Process,
    ] {
        assert_ne!(
            AcpFailure::AdapterInstall {
                kind,
                message: "detail".into()
            }
            .remedy(),
            Remedy::Retry
        );
    }
}

#[test]
fn transport_eof_uses_the_sdk_discriminator_not_english_copy() {
    use agent_client_protocol::schema::ProtocolVersion;
    use agent_client_protocol::v1::schema::InitializeRequest;
    use agent_client_protocol::{Channel, Client};
    use futures::StreamExt as _;

    let (transport, mut peer) = Channel::duplex();
    let error = smol::block_on(async {
        let request = async {
            let peer_task = smol::spawn(async move {
                // Close only after the request reached the peer, so it is a
                // real incoming EOF rather than a failed outgoing write.
                assert!(peer.rx.next().await.is_some());
                drop(peer);
            });
            let result = Client
                .v1()
                .connect_with(transport, async |cx| {
                    cx.send_request(InitializeRequest::new(ProtocolVersion::V1))
                        .block_task()
                        .await
                })
                .await;
            peer_task.await;
            result.unwrap_err()
        };
        // This GPUI-free test uses the real executor clock; bound the
        // request and peer shutdown so EOF regressions cannot hang CI.
        #[allow(clippy::disallowed_methods)]
        let timeout = smol::Timer::after(std::time::Duration::from_secs(5));
        match futures::future::select(Box::pin(request), Box::pin(timeout)).await {
            futures::future::Either::Left((error, _)) => error,
            futures::future::Either::Right(_) => panic!("EOF exchange exceeded its deadline"),
        }
    });
    let failure = AcpFailure::classify(&error);
    assert!(matches!(failure, AcpFailure::TransportClosed { .. }));
    assert_eq!(failure.remedy(), Remedy::Retry);
    assert_eq!(failure.message(), error.message);
    let same_text =
        AcpProtocolError::new(-32603, "Incoming transport closed").data(serde_json::json!({
            "reason": agent_client_protocol::INCOMING_TRANSPORT_CLOSED_REASON,
            "method": "session/prompt"
        }));
    assert!(matches!(
        AcpFailure::classify(&same_text),
        AcpFailure::Unclassified { .. }
    ));
}

fn err(code: i32, message: &str, error_kind: Option<&str>) -> AcpProtocolError {
    let mut e = AcpProtocolError::new(code, message);
    if let Some(kind) = error_kind {
        e = e.data(serde_json::json!({ "errorKind": kind }));
    }
    e
}

/// The wire capture that motivated this module: a `session/prompt` that
/// came back `-32000` with no `data` at all.
#[test]
fn auth_required_code_classifies_without_any_data() {
    let failure = AcpFailure::classify(&err(-32000, "Authentication required", None));
    assert_eq!(
        failure,
        AcpFailure::AuthRequired {
            message: "Authentication required".to_owned()
        }
    );
    assert_eq!(failure.remedy(), Remedy::Reauthenticate);
}

/// The second wire capture: an auth failure that arrives as a *generic*
/// internal error and is only identifiable through `data.errorKind`.
#[test]
fn org_not_allowed_arrives_as_internal_error_and_is_not_reauthenticable() {
    let failure = AcpFailure::classify(&err(
        -32603,
        "Internal error: Your organization has disabled Claude subscription access",
        Some("oauth_org_not_allowed"),
    ));
    assert_eq!(
        failure.remedy(),
        Remedy::ExternalAction,
        "re-login cannot lift an org policy; offering it would send the user \
             through a browser flow that lands them right back here"
    );
}

/// Both auth shapes must reach the same remedy, so losing either detection
/// path still leaves the user with a working button.
#[test]
fn both_authentication_shapes_agree_on_the_remedy() {
    let by_code = AcpFailure::classify(&err(-32000, "Authentication required", None));
    let by_kind = AcpFailure::classify(&err(-32603, "auth failed", Some("authentication_failed")));
    assert_eq!(by_code.remedy(), Remedy::Reauthenticate);
    assert_eq!(by_kind.remedy(), Remedy::Reauthenticate);
}

#[test]
fn every_known_error_kind_maps_to_its_remedy() {
    let cases = [
        ("authentication_failed", Remedy::Reauthenticate),
        ("oauth_org_not_allowed", Remedy::ExternalAction),
        ("billing_error", Remedy::ExternalAction),
        ("rate_limit", Remedy::Retry),
        ("overloaded", Remedy::Retry),
        ("server_error", Remedy::Retry),
        ("invalid_request", Remedy::Configure),
        ("model_not_found", Remedy::Configure),
        ("max_output_tokens", Remedy::NoneAvailable),
        ("unknown", Remedy::NoneAvailable),
    ];
    for (wire, expected) in cases {
        assert_eq!(
            FailureKind::from_wire(wire).remedy(),
            expected,
            "errorKind {wire}"
        );
    }
}

/// The SDK adds variants between releases. An unrecognised one must stay
/// renderable rather than collapsing into the same bucket as "no data".
#[test]
fn unknown_error_kind_is_kept_whole() {
    let failure = AcpFailure::classify(&err(-32603, "something new", Some("teapot_error")));
    assert_eq!(
        failure,
        AcpFailure::Categorized {
            kind: FailureKind::Other("teapot_error".to_owned()),
            message: "something new".to_owned(),
        }
    );
    assert_eq!(failure.remedy(), Remedy::NoneAvailable);
    assert_eq!(failure.message(), "something new");
}

/// Wire capture (claude-agent-acp 0.115.0, platform package removed):
/// the cause travels only in `data.details`.
#[test]
fn details_follow_the_protocol_message() {
    let native = "Claude native binary not found for darwin-arm64.";
    let worded = "Internal error: The Claude Code that CLAUDE_CODE_EXECUTABLE names is too old.";
    let cases = [
        (
            serde_json::json!({ "details": native }),
            format!("Internal error: {native}"),
            "SDK-wrapped thrown error",
        ),
        (
            serde_json::json!({ "details": "boom", "errorKind": "server_error" }),
            "Internal error: boom".to_owned(),
            "details alongside a category",
        ),
        (
            serde_json::json!({ "details": "Internal error" }),
            "Internal error".to_owned(),
            "details repeating the message",
        ),
        (
            serde_json::json!({ "details": "  " }),
            "Internal error".to_owned(),
            "blank details",
        ),
        (
            serde_json::json!({ "details": { "nested": true } }),
            "Internal error".to_owned(),
            "non-string details",
        ),
    ];
    for (data, expected, label) in cases {
        let error = AcpProtocolError::new(-32603, "Internal error").data(data);
        assert_eq!(AcpFailure::classify(&error).message(), expected, "{label}");
    }
    // The adapter's own wording already explains; raw details would repeat it.
    let error = AcpProtocolError::new(-32603, worded)
        .data(serde_json::json!({ "details": "unknown option '--initialize-fields'" }));
    assert_eq!(AcpFailure::classify(&error).message(), worded);
}

#[test]
fn internal_error_without_error_kind_is_unclassified() {
    let failure = AcpFailure::classify(&err(-32603, "Internal error: boom", None));
    assert_eq!(
        failure,
        AcpFailure::Unclassified {
            message: "Internal error: boom".to_owned()
        }
    );
    assert_eq!(failure.remedy(), Remedy::NoneAvailable);
}

/// `data` that is not an object, or carries no `errorKind`, must not panic
/// or be mistaken for a category.
#[test]
fn data_without_a_string_error_kind_is_unclassified() {
    let shapes = [
        serde_json::json!({ "other": "field" }),
        serde_json::json!({ "errorKind": 7 }),
        serde_json::json!("bare string"),
        serde_json::json!([1, 2, 3]),
    ];
    for data in shapes {
        let error = AcpProtocolError::new(-32603, "boom").data(data.clone());
        assert!(
            matches!(
                AcpFailure::classify(&error),
                AcpFailure::Unclassified { .. }
            ),
            "data {data}"
        );
    }
}

/// The message must not carry a pretty-printed `data` blob — that is the
/// JSON fragment users see on screen today.
#[test]
fn classified_message_drops_the_raw_data_blob() {
    let error = err(
        -32603,
        "Internal error: nope",
        Some("oauth_org_not_allowed"),
    );
    let failure = AcpFailure::classify(&error);
    assert_eq!(failure.message(), "Internal error: nope");
    assert!(
        !failure.message().contains("errorKind"),
        "structure belongs in the value, not in the text"
    );
    assert!(
        error.to_string().contains("errorKind"),
        "guards the premise: the protocol Display is what leaks it"
    );
}

#[test]
fn node_errors_map_to_their_kind_and_keep_their_guidance() {
    let cases = [
        (
            NodeError::UnsupportedPlatform("plan9".to_owned()),
            RuntimeKind::UnsupportedPlatform,
            Remedy::ExternalAction,
        ),
        (
            NodeError::Download("timed out".to_owned()),
            RuntimeKind::Download,
            Remedy::Retry,
        ),
        (
            NodeError::Checksum {
                expected: "aaa".to_owned(),
                actual: "bbb".to_owned(),
            },
            RuntimeKind::Checksum,
            Remedy::NoneAvailable,
        ),
        (
            NodeError::Extract("disk full".to_owned()),
            RuntimeKind::Extract,
            Remedy::Retry,
        ),
    ];
    for (error, expected_kind, expected_remedy) in cases {
        let expected_message = error.to_string();
        let failure = AcpFailure::from_node_error(&error);
        assert_eq!(
            failure,
            AcpFailure::Runtime {
                kind: expected_kind,
                message: expected_message,
            }
        );
        assert_eq!(failure.remedy(), expected_remedy);
    }
}

/// A checksum mismatch must never be offered as "try again".
#[test]
fn checksum_failure_is_not_retryable() {
    assert_eq!(RuntimeKind::Checksum.remedy(), Remedy::NoneAvailable);
}

/// The host synthesises a failure when a connection task dies without
/// emitting anything; it has no protocol error behind it.
#[test]
fn host_synthesised_failure_round_trips_its_message() {
    let failure = AcpFailure::unclassified("the agent stopped responding");
    assert_eq!(failure.message(), "the agent stopped responding");
    assert_eq!(failure.remedy(), Remedy::NoneAvailable);
    assert_eq!(failure.to_string(), "the agent stopped responding");
}

/// `daruda_flow` keeps a string-shaped failure; `Display` is that bridge.
#[test]
fn display_is_the_message() {
    let failure = AcpFailure::classify(&err(-32000, "Authentication required", None));
    assert_eq!(failure.to_string(), "Authentication required");
}
