use super::*;

/// `MoveTabLeft` → `move_tab_left`, the palette id of the same command.
fn palette_id(action_type: &str) -> String {
    let mut id = String::new();
    for (i, ch) in action_type.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 {
            id.push('_');
        }
        id.push(ch.to_ascii_lowercase());
    }
    id
}

/// A command the app binds a key to shows that key in the palette, so
/// the hint cannot go missing when a binding is added.
#[gpui::test]
fn a_bound_palette_command_shows_its_shortcut(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        crate::bind_keys::register_static_bindings(cx);
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let mut checked = 0;
        for binding in keymap.bindings() {
            let name = binding.action().name();
            let id = palette_id(name.rsplit("::").next().unwrap_or(name));
            let Some(entry) = PALETTE_ENTRIES.iter().find(|e| e.id == id) else {
                continue;
            };
            let bound: Vec<String> = binding
                .keystrokes()
                .iter()
                .map(|k| k.inner().unparse(cx.platform_info().os))
                .collect();
            let shown: Vec<String> = entry
                .shortcut
                .split_whitespace()
                .map(|k| {
                    gpui::Keystroke::parse_with_os(k, cx.platform_info().os)
                        .expect("valid shortcut")
                        .unparse(cx.platform_info().os)
                })
                .collect();
            assert_eq!(shown, bound, "palette entry `{id}`");
            checked += 1;
        }
        assert!(checked > 0, "no binding matched a palette entry");
    });
}

fn typed(query: &str) -> CommandPaletteState {
    let mut state = CommandPaletteState::default();
    state.open();
    for ch in query.chars() {
        let visible_len = state.visible().len();
        state.picker.on_key(&ch.to_string(), Some(ch), visible_len);
    }
    state
}

/// One arrow-down press, the way the key handler makes it.
fn press_down(state: &mut CommandPaletteState) {
    let visible_len = state.visible().len();
    state.picker.on_key("down", None, visible_len);
}

/// Labels + ids in the order the palette must present them, derived
/// here independently of `sorted_labels` so a change to the ordering
/// rule shows up as a failure rather than moving both sides at once.
fn alphabetical_entries() -> Vec<(String, &'static str)> {
    let mut entries: Vec<(String, &'static str)> = PALETTE_ENTRIES
        .iter()
        .map(|entry| ((entry.label)(), entry.id))
        .collect();
    entries.sort_by_cached_key(|(label, _)| label.to_lowercase());
    entries
}

fn label_of(id: &str) -> String {
    let entry = PALETTE_ENTRIES
        .iter()
        .find(|entry| entry.id == id)
        .expect("palette entry exists");
    (entry.label)()
}

#[test]
fn palette_open_close_lifecycle() {
    let state = CommandPaletteState::default();
    assert!(!state.is_open);
    assert!(state.picker.query().is_empty());

    let mut state = typed("old");
    state.open();
    assert!(state.is_open);
    assert!(state.picker.query().is_empty());
    assert_eq!(state.picker.focused_index(), 0);

    let mut state = typed("a");
    state.picker.focus(3);
    state.close();
    assert!(!state.is_open);
    assert!(state.picker.query().is_empty());
    assert_eq!(state.picker.focused_index(), 0);
}

/// A query that is only a subsequence of the label — no substring
/// anywhere in it — still reaches the command. This is the whole
/// point of the matcher swap.
#[test]
fn a_subsequence_query_finds_the_command() {
    let state = typed("mvproj");
    let ids: Vec<&str> = state
        .visible()
        .iter()
        .map(|&i| PALETTE_ENTRIES[i].id)
        .collect();
    assert!(
        ids.contains(&"move_project_to_group"),
        "`mvproj` should reach {:?}, got {ids:?}",
        label_of("move_project_to_group")
    );
    assert!(
        !label_of("move_project_to_group")
            .to_lowercase()
            .contains("mvproj"),
        "the query must not be a substring, or this proves nothing"
    );
}

/// With no query every candidate scores equally, so the order is
/// whatever `sorted_labels` handed the matcher — the alphabetically
/// first screenful, not the declaration order of `PALETTE_ENTRIES`.
#[test]
fn an_empty_query_lists_commands_alphabetically() {
    let state = typed("");
    let shown: Vec<String> = state
        .visible()
        .iter()
        .map(|&i| (PALETTE_ENTRIES[i].label)())
        .collect();
    let expected: Vec<String> = alphabetical_entries()
        .into_iter()
        .take(theme::PALETTE_MAX_VISIBLE)
        .map(|(label, _)| label)
        .collect();
    assert_eq!(shown, expected);
}

/// P1: the row the render path highlights and the action Enter runs
/// must be the same entry. Render walks `visible()` in order and
/// highlights `focused_index`; `focused_action_id` reads the same
/// vector at the same offset. Asserted on the action id — a second,
/// differently-ordered candidate list on either path would make the
/// highlighted label and the executed action disagree.
#[test]
fn the_highlighted_row_is_the_action_enter_runs() {
    // Expected row derived from `alphabetical_entries`, which restates
    // the ordering rule independently of `sorted_labels`: two rows down
    // from an empty query is the third alphabetical command.
    let alphabetical = alphabetical_entries();
    let mut state = typed("");
    press_down(&mut state);
    press_down(&mut state);
    assert_eq!(state.focused_action_id(), Some(alphabetical[2].1));

    // The same identity holds for a narrowed list, and at every row of
    // it: what the render draws at `focused_index` is what Enter runs.
    for query in ["", "split", "settings", "mvproj"] {
        let mut state = typed(query);
        let visible = state.visible();
        assert!(!visible.is_empty(), "query {query:?} matched nothing");
        for row in 0..visible.len() {
            state.picker.focus(row);
            let drawn = (PALETTE_ENTRIES[visible[row]].label)();
            let run = state.focused_action_id().map(label_of);
            assert_eq!(run.as_deref(), Some(drawn.as_str()), "query {query:?}");
        }
    }
}

#[test]
fn palette_filter_cases() {
    // An empty query offers every entry, capped at one screenful.
    let state = typed("");
    assert_eq!(state.visible().len(), theme::PALETTE_MAX_VISIBLE);

    // A prefix query ranks the entries that start with it first.
    let state = typed("split");
    let ids: Vec<&str> = state
        .visible()
        .iter()
        .map(|&i| PALETTE_ENTRIES[i].id)
        .collect();
    assert_eq!(
        ids.iter().take(2).copied().collect::<Vec<_>>(),
        vec!["split_down", "split_right"],
        "the two Split commands should outrank incidental subsequence hits: {ids:?}"
    );

    // Smart-case: a lowercase query is case-insensitive, but any
    // uppercase letter makes the whole query case-sensitive — so an
    // all-caps query finds nothing against the Title-Case labels.
    assert!(
        typed("quit")
            .visible()
            .iter()
            .any(|&i| PALETTE_ENTRIES[i].id == "quit")
    );
    assert!(
        typed("QUIT").visible().is_empty(),
        "smart-case went case-insensitive"
    );

    // Nothing matches — the overlay shows its empty row.
    assert!(typed("zzzzzzz").visible().is_empty());
}

#[test]
fn palette_entries_have_unique_ids() {
    let mut ids: Vec<&str> = PALETTE_ENTRIES.iter().map(|e| e.id).collect();
    let len = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), len, "duplicate palette entry IDs found");
}

/// Every Settings page is reachable from the palette, under its current
/// slug — a page added without an entry, or an entry left pointing at a
/// retired slug, fails here.
#[test]
fn every_settings_section_has_a_palette_entry() {
    for section in daruda_config::BuiltinSection::ALL {
        let id = format!("open_settings.{}", section.slug());
        assert!(
            PALETTE_ENTRIES.iter().any(|entry| entry.id == id),
            "missing palette entry {id}"
        );
    }
    let settings_entries = PALETTE_ENTRIES
        .iter()
        .filter(|entry| entry.id.starts_with("open_settings."))
        .count();
    assert_eq!(settings_entries, daruda_config::BuiltinSection::ALL.len());
}

/// Shortcut hints are chords, not display text: off macOS they must read
/// `Ctrl+…`, which a hand-written `"Cmd+T"` never did.
#[test]
fn palette_shortcuts_render_per_platform() {
    let entry = PALETTE_ENTRIES
        .iter()
        .find(|entry| entry.id == "new_tab")
        .expect("new_tab entry");
    assert_eq!(
        crate::surface::shortcut_display::display_for(entry.shortcut, false),
        "Ctrl+T"
    );
    assert_eq!(
        crate::surface::shortcut_display::display_for(entry.shortcut, true),
        "⌘T"
    );
}
