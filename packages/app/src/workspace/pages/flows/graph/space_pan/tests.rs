use super::*;
use gpui::{Keystroke, Modifiers, MouseDownEvent, px};

/// Not dragging — what most of these are about.
const IDLE: bool = false;

fn key(name: &str) -> Keystroke {
    Keystroke {
        modifiers: Modifiers::default(),
        key: name.to_string(),
        key_char: None,
    }
}

fn press(button: MouseButton) -> InputEvent {
    InputEvent::MouseDown(MouseDownEvent {
        button,
        position: Point::new(px(10.0), px(10.0)),
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    })
}

fn down(name: &str) -> InputEvent {
    InputEvent::KeyDown(gpui::KeyDownEvent {
        keystroke: key(name),
        is_held: false,
        prefer_character_input: false,
    })
}

fn up(name: &str) -> InputEvent {
    InputEvent::KeyUp(gpui::KeyUpEvent {
        keystroke: key(name),
    })
}

fn plugin() -> SpacePanPlugin {
    SpacePanPlugin::new(PanArmed::default())
}

fn pans(v: Verdict) -> bool {
    matches!(v, Verdict::PanFrom(_))
}

fn rearms(v: Verdict) -> bool {
    matches!(v, Verdict::Rearmed)
}

#[test]
fn a_drag_pans_only_while_the_key_is_down() {
    let mut p = plugin();
    assert!(!pans(p.absorb(&press(MouseButton::Left), IDLE)), "not held");

    assert!(rearms(p.absorb(&down(PAN_KEY), IDLE)), "the cursor changes");
    assert!(pans(p.absorb(&press(MouseButton::Left), IDLE)));

    assert!(rearms(p.absorb(&up(PAN_KEY), IDLE)));
    assert!(!pans(p.absorb(&press(MouseButton::Left), IDLE)), "released");
}

/// Holding a key repeats its key-down. Only the first changes anything, or
/// the pane would be told to repaint on every repeat.
#[test]
fn holding_the_key_down_rearms_once() {
    let mut p = plugin();
    assert!(rearms(p.absorb(&down(PAN_KEY), IDLE)));
    for _ in 0..3 {
        assert!(
            matches!(p.absorb(&down(PAN_KEY), IDLE), Verdict::Ignored),
            "already armed"
        );
    }
    assert!(pans(p.absorb(&press(MouseButton::Left), IDLE)));
}

/// Another key must not arm it, or every keystroke over the canvas would
/// turn the next click into a pan.
#[test]
fn another_key_arms_nothing() {
    let mut p = plugin();
    p.absorb(&down("a"), IDLE);
    assert!(!pans(p.absorb(&press(MouseButton::Left), IDLE)));
}

/// A key-up for something else must not disarm it either — the two keys
/// are tracked apart, and space is still down.
#[test]
fn another_keys_release_leaves_it_armed() {
    let mut p = plugin();
    p.absorb(&down(PAN_KEY), IDLE);
    p.absorb(&up("a"), IDLE);
    assert!(pans(p.absorb(&press(MouseButton::Left), IDLE)));
}

/// **The stuck-key guard.** Leaving the canvas with the key down sends its
/// release to whoever takes the focus, so the plugin would never hear it
/// and every later click would pan instead of select.
#[test]
fn leaving_the_canvas_forgets_the_key() {
    let mut p = plugin();
    p.absorb(&down(PAN_KEY), IDLE);
    assert!(rearms(p.absorb(&InputEvent::Hover(false), IDLE)));
    assert!(!pans(p.absorb(&press(MouseButton::Left), IDLE)));
}

/// **And the limit on that guard.** The canvas gives an interaction only
/// the moves and the release, so the hover still arrives mid-pan — and
/// dragging a graph past the pane's edge is ordinary. Disarming there
/// would cost a release and a fresh press before the next pan.
#[test]
fn leaving_the_canvas_mid_pan_keeps_the_key() {
    let mut p = plugin();
    p.absorb(&down(PAN_KEY), IDLE);
    let dragging = true;
    assert!(matches!(
        p.absorb(&InputEvent::Hover(false), dragging),
        Verdict::Ignored
    ));
    assert!(
        pans(p.absorb(&press(MouseButton::Left), IDLE)),
        "still armed"
    );
}

/// The right button is the context menu's, and the middle one already
/// pans on its own.
#[test]
fn only_the_left_button_pans() {
    let mut p = plugin();
    p.absorb(&down(PAN_KEY), IDLE);
    assert!(!pans(p.absorb(&press(MouseButton::Right), IDLE)));
}

/// **A pan must not outlive its interaction.** Only the release clears
/// `panning`, so an interaction ended any other way — cancelled by another
/// plugin, or a canvas rebuilt under it — would leave the closed hand drawn
/// over a canvas nobody is dragging, with nothing left to take it off.
#[test]
fn a_pan_without_an_interaction_is_put_right_on_the_next_event() {
    let mut p = plugin();
    p.absorb(&down(PAN_KEY), IDLE);
    assert!(pans(p.absorb(&press(MouseButton::Left), IDLE)), "panning");
    // What `on_event` does with that verdict, and what the drag then is.
    p.armed.set_panning(true);
    let dragging = true;
    p.absorb(&up(PAN_KEY), dragging);
    assert_eq!(
        p.armed.cursor(),
        Some(CursorReach::Dragging(CursorStyle::ClosedHand)),
        "the drag outlives the key"
    );

    // The interaction is gone without a release having been seen.
    let verdict = p.absorb(&InputEvent::Hover(true), IDLE);
    assert!(
        rearms(verdict),
        "the view is told, or the hand stays drawn on a stale frame"
    );
    assert_eq!(
        p.armed.cursor(),
        None,
        "nothing is held and nothing is moving"
    );
}

/// And it must not cut a pan that is genuinely running.
#[test]
fn a_running_pan_is_left_alone() {
    let mut p = plugin();
    p.absorb(&down(PAN_KEY), IDLE);
    p.absorb(&press(MouseButton::Left), IDLE);
    p.armed.set_panning(true);
    let dragging = true;
    assert!(matches!(
        p.absorb(&InputEvent::Hover(false), dragging),
        Verdict::Ignored
    ));
    assert_eq!(
        p.armed.cursor(),
        Some(CursorReach::Dragging(CursorStyle::ClosedHand))
    );
}

/// The pane reads this to draw the cursor, so it has to follow the key
/// rather than only the drag.
#[test]
fn the_key_alone_opens_the_hand() {
    let armed = PanArmed::default();
    assert_eq!(armed.cursor(), None, "the canvas draws its own pointer");

    armed.set_held(true);
    assert_eq!(
        armed.cursor(),
        Some(CursorReach::Hovered(CursorStyle::OpenHand))
    );

    armed.set_held(false);
    assert_eq!(armed.cursor(), None);
}

/// Moving the view closes it, and that beats the key: the two are read
/// together and the drag is the more specific answer.
#[test]
fn a_running_pan_closes_the_hand() {
    let armed = PanArmed::default();
    armed.set_held(true);
    armed.set_panning(true);
    assert_eq!(
        armed.cursor(),
        Some(CursorReach::Dragging(CursorStyle::ClosedHand))
    );

    armed.set_panning(false);
    assert_eq!(
        armed.cursor(),
        Some(CursorReach::Hovered(CursorStyle::OpenHand)),
        "still held"
    );
}

/// **Why the two are kept apart.** A key-up reaches the plugin mid-drag —
/// the canvas gives an interaction only the moves and the release — but
/// the pan carries on to the button, so the hand has to stay closed and
/// then leave the pointer alone rather than reopening.
#[test]
fn letting_the_key_go_mid_pan_keeps_the_hand_closed() {
    let armed = PanArmed::default();
    armed.set_held(true);
    armed.set_panning(true);

    armed.set_held(false);
    assert_eq!(
        armed.cursor(),
        Some(CursorReach::Dragging(CursorStyle::ClosedHand)),
        "the drag outlives the key"
    );

    armed.set_panning(false);
    assert_eq!(armed.cursor(), None, "and nothing is armed after it");
}
