use super::*;

fn pinned(nodes: &[&str]) -> PinSet {
    let mut set = PinSet::default();
    set.toggle(&nodes.iter().map(|n| NodeId::from(*n)).collect::<Vec<_>>());
    set
}

/// One button, and what it offers follows the selection rather than a mode
/// the person has to remember they are in.
#[test]
fn the_button_offers_the_direction_the_selection_is_not_already_in() {
    let none = PinSet::default();
    assert_eq!(action_for(&none, Vec::new()), PinAction::Unavailable);
    assert_eq!(
        action_for(&none, vec!["design".into()]),
        PinAction::Pin(vec!["design".into()])
    );
    assert_eq!(
        action_for(&pinned(&["design"]), vec!["design".into()]),
        PinAction::Unpin(vec!["design".into()])
    );
    assert_eq!(
        action_for(&pinned(&["design"]), vec!["design".into(), "build".into()]),
        PinAction::Pin(vec!["design".into(), "build".into()]),
        "one of the two is not pinned, so the press finishes the job"
    );
}
