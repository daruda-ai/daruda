use super::*;
use agent_client_protocol::v1::schema::{AuthMethod, InitializeResponse};

/// Deserialize an `initialize` response exactly as the wire delivers it.
fn advertised(auth_methods: serde_json::Value) -> Vec<AuthMethod> {
    let response: InitializeResponse = serde_json::from_value(serde_json::json!({
        "protocolVersion": 1,
        "agentCapabilities": {},
        "authMethods": auth_methods,
    }))
    .expect("an initialize response never fails to parse — every field degrades");
    response.auth_methods
}

/// The exact payload captured from the adapter once the client advertised
/// `auth.terminal` + `_meta["terminal-auth"]`.
fn captured() -> Vec<AuthMethod> {
    advertised(serde_json::json!([
        {
            "description": "Use Claude subscription ",
            "name": "Claude Subscription",
            "id": "claude-ai-login",
            "type": "terminal",
            "args": ["--cli", "auth", "login", "--claudeai"],
            "_meta": { "terminal-auth": {
                "command": "/Users/x/.nvm/versions/node/v22.19.0/bin/node",
                "args": [
                    "/Users/x/Library/Application Support/daruda/node/npx-cache/_npx/b555b4fead8494dc/node_modules/.bin/claude-agent-acp",
                    "--cli", "auth", "login", "--claudeai"
                ],
                "label": "Claude Login"
            }}
        },
        {
            "description": "Use Anthropic Console (API usage billing)",
            "name": "Anthropic Console",
            "id": "console-login",
            "type": "terminal",
            "args": ["--cli", "auth", "login", "--console"],
            "_meta": { "terminal-auth": {
                "command": "/Users/x/.nvm/versions/node/v22.19.0/bin/node",
                "args": [
                    "/Users/x/Library/Application Support/daruda/node/npx-cache/_npx/b555b4fead8494dc/node_modules/.bin/claude-agent-acp",
                    "--cli", "auth", "login", "--console"
                ],
                "label": "Anthropic Console Login"
            }}
        }
    ]))
}

/// The canary for the whole feature: the agent's `terminal` methods have to
/// survive the SDK's own deserializer before this module ever sees them.
///
/// `InitializeResponse::auth_methods` is `VecSkipError`, so a shape the SDK
/// cannot read is dropped **silently** — the login methods would vanish with
/// no error anywhere. The v2 schema module reads `methodId` where the agent
/// sends `id`, and rejects `type: "terminal"` in its catch-all variant, so
/// moving off `schema::v1` is exactly that silent loss.
#[test]
fn the_agents_terminal_methods_survive_the_sdks_own_parser() {
    let methods = captured();
    assert_eq!(
        methods.len(),
        2,
        "the SDK dropped an advertised method instead of parsing it"
    );
    assert!(
        methods.iter().all(|m| matches!(m, AuthMethod::Terminal(_))),
        "the agent advertises terminal-type logins: {methods:?}"
    );
}

#[test]
fn the_captured_payload_yields_both_methods_with_their_billing() {
    let methods = parse_login_methods(&captured());
    assert_eq!(methods.len(), 2);
    assert_eq!(methods[0].kind, LoginMethodKind::Subscription);
    assert_eq!(methods[1].kind, LoginMethodKind::MeteredApi);
}

/// The distinction the whole type exists to protect: only the
/// subscription login may be offered without a billing warning.
#[test]
fn only_the_subscription_login_is_a_safe_default() {
    let methods = parse_login_methods(&captured());
    assert!(methods[0].kind.is_safe_default());
    assert!(
        !methods[1].kind.is_safe_default(),
        "Console login starts per-token billing — never the silent default"
    );
}

/// An agent that adds a method later must not be surfaced as if it were
/// free just because we don't recognize it.
#[test]
fn an_unrecognized_method_is_never_a_safe_default() {
    let kind = LoginMethodKind::from_id("some-future-login");
    assert_eq!(
        kind,
        LoginMethodKind::Unrecognized("some-future-login".to_owned())
    );
    assert!(!kind.is_safe_default());
}

/// The agent's own paths contain spaces. Joining on a space would run
/// `/Users/x/Library/Application` and pass the rest as arguments.
#[test]
fn the_shell_line_quotes_paths_that_contain_spaces() {
    let methods = parse_login_methods(&captured());
    let line = methods[0]
        .command
        .as_ref()
        .expect("the capture carries a terminal-auth block")
        .to_shell_line();
    assert!(
            line.contains("'/Users/x/Library/Application Support/daruda/node/npx-cache/_npx/b555b4fead8494dc/node_modules/.bin/claude-agent-acp'"),
            "the spaced path must survive as one word: {line}"
        );
    assert!(line.ends_with("--cli auth login --claudeai"));
    // Round-trips back to the exact argv the agent handed over.
    let parsed = shell_words::split(&line).expect("the line re-splits");
    assert_eq!(parsed.len(), 6);
    assert_eq!(parsed[0], "/Users/x/.nvm/versions/node/v22.19.0/bin/node");
}

/// Without the companion `_meta` flag only `args` arrives. That is the
/// documented shape, not a malformed one — the entry stays, minus a
/// runnable command, and the host derives its own.
#[test]
fn a_method_without_the_meta_block_is_kept_without_a_command() {
    let methods = parse_login_methods(&advertised(serde_json::json!([{
        "id": "claude-ai-login",
        "name": "Claude Subscription",
        "type": "terminal",
        "args": ["--cli", "auth", "login", "--claudeai"]
    }])));
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].kind, LoginMethodKind::Subscription);
    assert_eq!(methods[0].command, None);
}

/// The area is marked unstable upstream, so every reshape must degrade to
/// "fewer methods", never to a panic or a half-built command.
#[test]
fn reshaped_entries_are_dropped_rather_than_half_read() {
    let methods = parse_login_methods(&advertised(serde_json::json!([
        {"name": "no id at all", "type": "terminal"},
        {"id": 7, "type": "terminal"},
        "a bare string",
        {"id": "x", "name": "X", "type": "terminal",
         "_meta": {"terminal-auth": {"command": "node"}}},
        {"id": "y", "name": "Y", "type": "terminal",
         "_meta": {"terminal-auth": {"command": "node", "args": [1, 2]}}}
    ])));
    // The two malformed `_meta` blocks still yield a usable entry — just
    // without a command; the three unreadable shapes are dropped by the
    // SDK's own `VecSkipError` before this module sees them.
    assert_eq!(methods.len(), 2);
    assert!(methods.iter().all(|m| m.command.is_none()));
}

/// An agent type this module does not model still has to survive as an
/// entry — its id is what decides the billing, not its ACP method type.
#[test]
fn a_non_terminal_method_is_still_read() {
    let methods = parse_login_methods(&advertised(serde_json::json!([{
        "id": "console-login",
        "name": "Anthropic Console"
    }])));
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].kind, LoginMethodKind::MeteredApi);
    assert_eq!(methods[0].command, None);
}

/// What an agent running on a remote host advertises instead. It is a
/// different method entirely — one entry, a different id, and no console
/// option — so a build that only knows the local pair reports the only way
/// in as a method of unknown billing.
fn captured_remote() -> Vec<AuthMethod> {
    advertised(serde_json::json!([{
        "description": "Run `claude /login` in the terminal",
        "name": "Log in with Claude",
        "id": "claude-login",
        "type": "terminal",
        "args": ["--cli"],
        "_meta": { "terminal-auth": {
            "command": "/usr/bin/node",
            "args": ["/remote/claude-agent-acp", "--cli"],
            "label": "Claude Login"
        }}
    }]))
}

#[test]
fn the_remote_login_is_recognized_rather_than_unknown() {
    let methods = parse_login_methods(&captured_remote());
    assert_eq!(methods.len(), 1);
    assert_eq!(
        methods[0].kind,
        LoginMethodKind::Interactive,
        "the remote flow is known, not a method this build has never seen"
    );
}

/// The user picks any billing choice inside the flow and sees it there, so
/// there is nothing a host would be deciding on their behalf. Offering it
/// has to stay possible — on a remote host it is the only way in.
#[test]
fn the_remote_login_may_be_offered_without_a_billing_warning() {
    let methods = parse_login_methods(&captured_remote());
    assert!(methods[0].kind.is_safe_default());
}

/// The command it hands over runs the CLI itself, with no flag selecting a
/// billing path — the choice happens inside.
#[test]
fn the_remote_login_command_selects_no_billing_path() {
    let methods = parse_login_methods(&captured_remote());
    let line = methods[0]
        .command
        .as_ref()
        .expect("the remote method carries a terminal-auth block")
        .to_shell_line();
    assert!(!line.contains("--console"), "{line}");
    assert!(!line.contains("--claudeai"), "{line}");
}

#[test]
fn no_advertised_methods_is_an_empty_list_not_an_error() {
    assert!(parse_login_methods(&[]).is_empty());
}
