use super::*;

fn choices(steps: PaneChoice<TailWindow>, calls: PaneChoice<TailWindow>) -> TailChoices {
    TailChoices { steps, calls }
}

fn following(window: TailWindow) -> TailChoices {
    choices(PaneChoice::Seeded(window), PaneChoice::Seeded(window))
}

#[test]
fn the_chip_names_the_current_window() {
    assert!(
        tail_window_chip_label(following(TailWindow::All))
            .contains(&daruda_transcript::editor::range::all_label())
    );
    let last = TailWindow::last(TAIL_WINDOW_CHOICES[0]);
    assert_ne!(
        tail_window_chip_label(following(last)),
        tail_window_chip_label(following(TailWindow::All))
    );
}

/// The second slot costs bar width, so it appears only when the call level
/// withholds something the steps slot does not already state.
#[test]
fn the_chip_spends_its_second_slot_only_on_a_call_window_of_its_own() {
    let seeded = |steps, calls| {
        tail_window_chip_label(choices(
            PaneChoice::Seeded(steps),
            PaneChoice::Seeded(calls),
        ))
    };
    let all = daruda_transcript::editor::range::all_label();

    // Nothing of its own to say: same window as the steps, or no window.
    assert_eq!(
        seeded(TailWindow::All, TailWindow::All),
        seeded_one(all.clone())
    );
    assert_eq!(
        seeded(TailWindow::Last(3), TailWindow::All),
        seeded_one(daruda_transcript::editor::range::count_label(3)),
        "a call level that withholds nothing must not restate the steps"
    );
    assert_eq!(
        seeded(TailWindow::Last(2), TailWindow::Last(2)),
        seeded_one(daruda_transcript::editor::range::count_label(2))
    );

    // Its own window: both slots, both values named.
    let split = seeded(TailWindow::All, TailWindow::Last(3));
    assert_ne!(split, seeded_one(all.clone()));
    assert!(
        split.contains('3') && split.contains(&all),
        "the split label names both: {split}"
    );
    let both = seeded(TailWindow::Last(10), TailWindow::Last(3));
    assert!(
        both.contains("10") && both.contains('3'),
        "the split label names both: {both}"
    );
}

/// The single-slot chip, as the collapsed cases above must all render.
fn seeded_one(value: String) -> String {
    s::agent_chat::tail_window_chip(&value)
}

/// The mark is about following config, not about the value — and one level
/// pinned is enough to take the axis off the default.
#[test]
fn either_level_marks_the_chip() {
    let all = TailWindow::All;
    let baseline = tail_window_chip_label(following(all));
    for pinned in [
        choices(PaneChoice::Chosen(all), PaneChoice::Seeded(all)),
        choices(PaneChoice::Seeded(all), PaneChoice::Chosen(all)),
    ] {
        assert_ne!(tail_window_chip_label(pinned), baseline);
        assert!(!pinned.is_following());
    }
    assert!(following(all).is_following());
}
