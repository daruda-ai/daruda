use super::*;

#[test]
fn mirror_into_preserves_oauth_account_and_copies_mcp_servers() {
    let home = tempfile::tempdir().expect("home tempdir");
    let canonical_path = home.path().join(CLAUDE_JSON_FILE);
    std::fs::write(
        &canonical_path,
        serde_json::json!({
            "mcpServers": {
                "shared-server": {
                    "command": "npx",
                    "args": ["shared-mcp"],
                }
            },
            "someOtherUserKey": "ignored",
        })
        .to_string(),
    )
    .expect("write canonical .claude.json");

    let config_dir = tempfile::tempdir().expect("config_dir tempdir");
    let account_path = config_dir.path().join(CLAUDE_JSON_FILE);
    std::fs::write(
        &account_path,
        serde_json::json!({
            "oauthAccount": {
                "emailAddress": "managed@example.com",
            },
        })
        .to_string(),
    )
    .expect("write account .claude.json");

    mirror_into(&canonical_path, config_dir.path());

    let merged: Value = serde_json::from_str(
        &std::fs::read_to_string(&account_path).expect("read merged account file"),
    )
    .expect("parse merged account file");
    assert_eq!(
        merged["mcpServers"]["shared-server"]["command"],
        Value::String("npx".to_string()),
        "mirrored mcpServers must land in the account file"
    );
    assert_eq!(
        merged["oauthAccount"]["emailAddress"],
        Value::String("managed@example.com".to_string()),
        "pre-existing oauthAccount must be preserved"
    );
}

#[test]
fn mirror_into_no_op_when_canonical_missing() {
    let home = tempfile::tempdir().expect("home tempdir");
    let canonical_path = home.path().join(CLAUDE_JSON_FILE);
    // Canonical file was never created.

    let config_dir = tempfile::tempdir().expect("config_dir tempdir");
    let account_path = config_dir.path().join(CLAUDE_JSON_FILE);
    std::fs::write(
        &account_path,
        serde_json::json!({"oauthAccount": {"emailAddress": "managed@example.com"}}).to_string(),
    )
    .expect("write account .claude.json");

    mirror_into(&canonical_path, config_dir.path());

    let untouched: Value =
        serde_json::from_str(&std::fs::read_to_string(&account_path).expect("read account file"))
            .expect("parse account file");
    assert_eq!(
        untouched["oauthAccount"]["emailAddress"],
        Value::String("managed@example.com".to_string()),
        "account file must be left untouched when the canonical read fails"
    );
    assert!(
        untouched.get(MCP_SERVERS_KEY).is_none(),
        "no mcpServers key should be introduced on a canonical-missing no-op"
    );
}
#[test]
fn preparation_preserves_account_edits_empty_maps_and_invalid_files() {
    let home = tempfile::tempdir().unwrap();
    let canonical = home.path().join(CLAUDE_JSON_FILE);
    std::fs::write(
        &canonical,
        r#"{"mcpServers":{"shared":{"command":"shared"}}}"#,
    )
    .unwrap();
    let account = tempfile::tempdir().unwrap();
    let path = account.path().join(CLAUDE_JSON_FILE);
    for source in [
        r#"{"mcpServers":{"private":{"command":"private"}},"projects":{"/a":{}}}"#,
        r#"{"mcpServers":{},"oauthAccount":{"id":"account-a"}}"#,
        "{broken",
        "[]",
    ] {
        std::fs::write(&path, source).unwrap();
        mirror_into(&canonical, account.path());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    }
}
