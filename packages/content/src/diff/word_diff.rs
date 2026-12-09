//! Word-level diff computation for the diff viewer.
//!
//! Consecutive removed/added sections are paired by position for
//! intra-line highlighting with `similar`; surplus or very long lines are left
//! un-highlighted. GPUI-free and background-executor safe.

use similar::{ChangeTag, TextDiff};

use super::{DiffHunk, DiffLine, WordChange};

/// Maximum line byte length for which word diff is computed. Lines longer than
/// this are left without intra-line highlights (performance guard).
const WORD_DIFF_LINE_LIMIT: usize = 300;

/// Annotate consecutive removed/added blocks with word-level change ranges.
pub fn apply_word_diff(hunks: &mut [DiffHunk]) {
    for hunk in hunks.iter_mut() {
        let mut i = 0;
        while i < hunk.lines.len() {
            // Skip until a Removed line.
            if !matches!(hunk.lines[i], DiffLine::Removed { .. }) {
                i += 1;
                continue;
            }

            // Collect a consecutive run of Removed lines.
            let removed_start = i;
            while i < hunk.lines.len() && matches!(hunk.lines[i], DiffLine::Removed { .. }) {
                i += 1;
            }
            let removed_end = i;

            // Must be immediately followed by Added lines.
            if i >= hunk.lines.len() || !matches!(hunk.lines[i], DiffLine::Added { .. }) {
                continue;
            }

            // Collect a consecutive run of Added lines.
            let added_start = i;
            while i < hunk.lines.len() && matches!(hunk.lines[i], DiffLine::Added { .. }) {
                i += 1;
            }
            let added_end = i;

            // Own the run text so the borrow ends before writing results back.
            let removed: Vec<String> = (removed_start..removed_end)
                .map(|k| match &hunk.lines[k] {
                    DiffLine::Removed { content, .. } => content.clone(),
                    _ => unreachable!(),
                })
                .collect();
            let added: Vec<String> = (added_start..added_end)
                .map(|k| match &hunk.lines[k] {
                    DiffLine::Added { content, .. } => content.clone(),
                    _ => unreachable!(),
                })
                .collect();

            let (removed_changes, added_changes) = word_diff_runs(&removed, &added);

            for (k, changes) in removed_changes.into_iter().enumerate() {
                if let DiffLine::Removed { word_changes, .. } = &mut hunk.lines[removed_start + k] {
                    *word_changes = changes;
                }
            }
            for (k, changes) in added_changes.into_iter().enumerate() {
                if let DiffLine::Added { word_changes, .. } = &mut hunk.lines[added_start + k] {
                    *word_changes = changes;
                }
            }
        }
    }
}

/// Pair removed/added runs by position; surplus lines stay un-highlighted so
/// uneven blocks degrade gracefully instead of losing all word diff.
fn word_diff_runs(
    removed: &[String],
    added: &[String],
) -> (Vec<Vec<WordChange>>, Vec<Vec<WordChange>>) {
    let mut removed_changes = vec![Vec::new(); removed.len()];
    let mut added_changes = vec![Vec::new(); added.len()];

    let paired = removed.len().min(added.len());
    for j in 0..paired {
        let old = &removed[j];
        let new = &added[j];

        // Skip very long lines to keep diffing responsive.
        if old.len() > WORD_DIFF_LINE_LIMIT || new.len() > WORD_DIFF_LINE_LIMIT {
            continue;
        }

        let (old_changes, new_changes) = compute_word_diff(old, new);
        removed_changes[j] = old_changes;
        added_changes[j] = new_changes;
    }

    (removed_changes, added_changes)
}

/// Split a string into tokens for word-level diffing.
///
/// Each token is either a run of word characters (letters, digits, `_`) or a
/// single non-word character (whitespace, punctuation, operator, …). This
/// gives natural code-word boundaries without requiring Unicode segmentation.
fn tokenize(s: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0usize;
    let mut in_word = false;

    for (i, ch) in s.char_indices() {
        let is_word_ch = ch.is_alphanumeric() || ch == '_';
        if in_word && !is_word_ch {
            tokens.push(&s[start..i]);
            start = i;
            in_word = false;
        } else if !in_word && is_word_ch {
            if start < i {
                // Each non-word character is its own single token.
                for (j, c) in s[start..i].char_indices() {
                    let abs = start + j;
                    tokens.push(&s[abs..abs + c.len_utf8()]);
                }
            }
            start = i;
            in_word = true;
        } else if !in_word {
            // Accumulate each non-word char as its own token on the next transition.
        }
    }
    // Flush the final segment.
    if start < s.len() {
        if in_word {
            tokens.push(&s[start..]);
        } else {
            for (j, c) in s[start..].char_indices() {
                let abs = start + j;
                tokens.push(&s[abs..abs + c.len_utf8()]);
            }
        }
    }
    tokens
}

/// Compute word-level diff between two strings.
/// Returns `(old_changes, new_changes)` where each `WordChange` is a byte
/// range within its respective string that should be highlighted.
/// Adjacent changed tokens are coalesced into a single range.
pub(super) fn compute_word_diff(old: &str, new: &str) -> (Vec<WordChange>, Vec<WordChange>) {
    let old_tokens = tokenize(old);
    let new_tokens = tokenize(new);

    let diff = TextDiff::from_slices(&old_tokens, &new_tokens);

    let mut old_changes: Vec<WordChange> = Vec::new();
    let mut new_changes: Vec<WordChange> = Vec::new();
    let mut old_pos = 0usize;
    let mut new_pos = 0usize;

    for change in diff.iter_all_changes() {
        let token = change.value();
        let bytes = token.len();
        match change.tag() {
            ChangeTag::Equal => {
                old_pos += bytes;
                new_pos += bytes;
            }
            ChangeTag::Delete => {
                match old_changes.last_mut() {
                    Some(last) if last.end == old_pos => last.end += bytes,
                    _ => old_changes.push(WordChange {
                        start: old_pos,
                        end: old_pos + bytes,
                    }),
                }
                old_pos += bytes;
            }
            ChangeTag::Insert => {
                match new_changes.last_mut() {
                    Some(last) if last.end == new_pos => last.end += bytes,
                    _ => new_changes.push(WordChange {
                        start: new_pos,
                        end: new_pos + bytes,
                    }),
                }
                new_pos += bytes;
            }
        }
    }

    (old_changes, new_changes)
}

// ----------------------------------------------------------------
// Tests
// ----------------------------------------------------------------

#[cfg(test)]
mod tests;
