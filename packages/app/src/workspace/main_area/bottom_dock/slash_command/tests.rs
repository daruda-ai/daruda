use super::*;

fn cmd(name: &str, input: SlashCommandInput) -> SlashCommand {
    SlashCommand {
        name: name.to_string(),
        description: String::new(),
        input,
    }
}

#[test]
fn current_line_before_cursor_takes_last_line() {
    assert_eq!(current_line_before_cursor(""), "");
    assert_eq!(current_line_before_cursor("/com"), "/com");
    assert_eq!(current_line_before_cursor("hello\n/com"), "/com");
    assert_eq!(current_line_before_cursor("a\nb\n  /x"), "  /x");
    // A trailing newline yields an empty current line.
    assert_eq!(current_line_before_cursor("/com\n"), "");
}

#[test]
fn is_command_position_matches_lone_slash_token() {
    assert!(!is_command_position(""));
    assert!(is_command_position("/"));
    assert!(is_command_position("/com"));
    assert!(is_command_position("  /x"));
    assert!(!is_command_position("/com arg"));
    assert!(!is_command_position("a /x"));
    assert!(!is_command_position("x"));
}

#[test]
fn token_end_len_stops_at_whitespace() {
    // Empty input: cursor already at boundary.
    assert_eq!(token_end_len(""), 0);
    // Entire token after cursor.
    assert_eq!(token_end_len("mand"), 4);
    // Stops before the space.
    assert_eq!(token_end_len("mand foo"), 4);
    // Newline counts as whitespace: immediate boundary.
    assert_eq!(token_end_len("\nx"), 0);
    // Leading spaces: immediate boundary.
    assert_eq!(token_end_len("  x"), 0);
}

#[test]
fn with_builtin_clear_prepends_when_absent() {
    let cmds = vec![cmd("commit", SlashCommandInput::NoInput)];
    let merged = with_builtin_clear(cmds);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].name, "clear");
    assert!(matches!(merged[0].input, SlashCommandInput::NoInput));
    assert_eq!(merged[1].name, "commit");
}

#[test]
fn with_builtin_clear_replaces_agent_advertised_entry() {
    let cmds = vec![
        cmd("commit", SlashCommandInput::NoInput),
        cmd(
            "clear",
            SlashCommandInput::FreeText {
                hint: "what".to_string(),
            },
        ),
    ];
    let merged = with_builtin_clear(cmds);
    // Daruda's own `/clear` replaces the agent-advertised entry — dispatch
    // always intercepts `/clear` locally with no argument, regardless of
    // what the agent advertises, so exactly one `clear` remains and it's
    // daruda's `NoInput` entry with daruda's description.
    assert_eq!(merged.len(), 2);
    let clear_count = merged.iter().filter(|c| c.name == "clear").count();
    assert_eq!(clear_count, 1);
    let clear = merged.iter().find(|c| c.name == "clear").unwrap();
    assert!(matches!(clear.input, SlashCommandInput::NoInput));
    assert_eq!(clear.description, s::agent_chat::clear_command_desc());
}

#[test]
fn matching_commands_filters_by_prefix() {
    let cmds = vec![
        cmd("commit", SlashCommandInput::NoInput),
        cmd("compact", SlashCommandInput::NoInput),
        cmd(
            "clear",
            SlashCommandInput::FreeText {
                hint: "what".to_string(),
            },
        ),
    ];
    let names: Vec<&str> = matching_commands(&cmds, "com")
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, vec!["commit", "compact"]);

    // Empty prefix matches everything.
    assert_eq!(matching_commands(&cmds, "").len(), 3);
    // No match.
    assert!(matching_commands(&cmds, "zzz").is_empty());
}

#[test]
fn slash_match_covers_the_whole_token_under_the_cursor() {
    let cmds = vec![
        cmd("commit", SlashCommandInput::NoInput),
        cmd(
            "review",
            SlashCommandInput::FreeText {
                hint: "what".to_string(),
            },
        ),
    ];
    let text = "hello\n/com|mand rest".replace('|', "");
    let cursor = "hello\n/com".len();
    let matched = slash_match(&text, cursor, &cmds).expect("in command position");
    assert_eq!(&text[matched.token.clone()], "/command");
    assert_eq!(matched.items.len(), 1);
    assert_eq!(matched.items[0].insert, "/commit");

    let matched = slash_match("/re", 3, &cmds).expect("matches review");
    assert_eq!(matched.items[0].insert, "/review ");
}

#[test]
fn slash_match_is_none_outside_command_position_or_without_matches() {
    let cmds = vec![cmd("commit", SlashCommandInput::NoInput)];
    assert!(slash_match("say /com", 8, &cmds).is_none());
    assert!(slash_match("/zzz", 4, &cmds).is_none());
    assert!(slash_match("/commit now", 11, &cmds).is_none());
}
