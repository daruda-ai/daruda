//! Which nodes this pane will reuse instead of running, and what the pin
//! button offers.
//!
//! The pin set and the rule for when a pin stops holding are the flow crate's
//! (`daruda_flow::pin`); the pane owns one set and the button that edits it.

pub(in crate::workspace) use daruda_flow::pin::{PinDropped, PinSet, Surviving, surviving};

use daruda_flow::NodeId;

/// What the pin button offers, given what is selected.
///
/// The nodes ride inside the variants because the tooltip names them and the
/// press acts on them, and a list beside a verb is a pair that can disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum PinAction {
    /// Nothing selected whose output could be reused.
    Unavailable,
    Pin(Vec<NodeId>),
    Unpin(Vec<NodeId>),
}

/// What one press of the pin button would do to `reusable` — the selected
/// nodes that have an output at all.
pub(in crate::workspace) fn action_for(pins: &PinSet, reusable: Vec<NodeId>) -> PinAction {
    if reusable.is_empty() {
        PinAction::Unavailable
    } else if reusable.iter().all(|node| pins.contains(node)) {
        PinAction::Unpin(reusable)
    } else {
        PinAction::Pin(reusable)
    }
}

#[cfg(test)]
mod tests;
