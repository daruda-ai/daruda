//! Slash-command completion for the bottom-dock composer.
//!
//! When a `/`-prefixed token is typed at the start of the current line while
//! an AgentChat pane is focused, the composer lists the ACP-advertised
//! commands stored on `AgentChatView::available_commands` (`daruda_chat`).
//! The list is daruda's own: [`slash_match`] computes it from the text and
//! cursor, the composer ops keep it on the input dock, and the dock renders
//! it above the field. Accepting routes back through
//! [`Workspace::complete_slash_command`](crate::workspace::Workspace) for the
//! adaptive send.
//!
//! Everything here is pure and GPUI-free, so it is tested below.

use std::ops::Range;

use daruda_acp::{SlashCommand, SlashCommandInput};

use crate::surface::strings as s;
use daruda_chat::slash_dispatch::CLEAR_COMMAND_NAME;

/// Removes any agent-advertised `/clear` entry and prepends daruda's own
/// built-in one. Dispatch (`classify_slash`) always intercepts `/clear`
/// locally and ignores arguments — regardless of what the agent advertises —
/// so daruda's entry (with its own description and `NoInput`) must be the
/// only one shown, or the menu misrepresents what actually happens on
/// submit.
pub(in crate::workspace) fn with_builtin_clear(
    mut commands: Vec<SlashCommand>,
) -> Vec<SlashCommand> {
    commands.retain(|c| c.name != CLEAR_COMMAND_NAME);
    commands.insert(
        0,
        SlashCommand {
            name: CLEAR_COMMAND_NAME.to_string(),
            description: s::agent_chat::clear_command_desc(),
            input: SlashCommandInput::NoInput,
        },
    );
    commands
}

/// The substring after the last `\n` — the line the cursor is on. The
/// bottom-dock input is multi-line, so the command match must be scoped to the
/// current line rather than the whole buffer.
fn current_line_before_cursor(text_before_cursor: &str) -> &str {
    match text_before_cursor.rfind('\n') {
        Some(nl) => &text_before_cursor[nl + 1..],
        None => text_before_cursor,
    }
}

/// True iff the line matches `^\s*/[^\s]*$` — optional leading whitespace, a
/// `/`, then zero or more non-whitespace chars, and nothing else. No regex: a
/// command is being typed when, after trimming leading whitespace, the line
/// starts with `/` and the remainder contains no whitespace.
fn is_command_position(line_before_cursor: &str) -> bool {
    let trimmed = line_before_cursor.trim_start();
    let Some(rest) = trimmed.strip_prefix('/') else {
        return false;
    };
    !rest.chars().any(char::is_whitespace)
}

/// Byte length from the cursor to the end of the current token: stops at the
/// first whitespace or newline (or end of text). 0 when the cursor is already
/// at a token boundary (the common end-of-input case).
fn token_end_len(after_cursor: &str) -> usize {
    after_cursor
        .find(|c: char| c.is_whitespace())
        .unwrap_or(after_cursor.len())
}

/// Commands whose name starts with `prefix` (the chars after the `/`).
fn matching_commands<'a>(commands: &'a [SlashCommand], prefix: &str) -> Vec<&'a SlashCommand> {
    commands
        .iter()
        .filter(|c| c.name.starts_with(prefix))
        .collect()
}

/// One command the list offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct SlashItem {
    pub(in crate::workspace) name: String,
    pub(in crate::workspace) description: String,
    /// What accepting writes over the token: `/name`, plus a trailing space
    /// when the command takes an argument, so the user lands on it.
    pub(in crate::workspace) insert: String,
}

/// The commands matching the `/`-token under the cursor, and the byte range
/// of that token (from the `/` through the end of the token, so accepting
/// mid-token leaves no trailing fragment).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) struct SlashMatch {
    pub(in crate::workspace) token: Range<usize>,
    pub(in crate::workspace) items: Vec<SlashItem>,
}

/// The list for `text` with the cursor at byte `cursor`, or `None` when the
/// cursor is not in command position or nothing matches.
pub(in crate::workspace) fn slash_match(
    text: &str,
    cursor: usize,
    commands: &[SlashCommand],
) -> Option<SlashMatch> {
    let before = text.get(..cursor)?;
    let line = current_line_before_cursor(before);
    if !is_command_position(line) {
        return None;
    }
    // Chars after the `/` on the current line.
    let prefix = &line.trim_start()[1..];
    let start = cursor - prefix.len() - 1;
    let end = cursor + token_end_len(&text[cursor..]);
    let items: Vec<SlashItem> = matching_commands(commands, prefix)
        .into_iter()
        .map(|c| SlashItem {
            name: c.name.clone(),
            description: c.description.clone(),
            insert: match &c.input {
                SlashCommandInput::NoInput => format!("/{}", c.name),
                SlashCommandInput::FreeText { .. } => format!("/{} ", c.name),
            },
        })
        .collect();
    (!items.is_empty()).then_some(SlashMatch {
        token: start..end,
        items,
    })
}

#[cfg(test)]
mod tests;
