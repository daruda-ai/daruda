//! What a line the person just drew means to the file.
//!
//! GPUI-free, and deliberately blind to the canvas: every name here is a
//! [`NodeId`] — the id the flow file uses — so a canvas node id cannot reach
//! this module at all. Translating one into the other is the caller's job, and
//! that boundary is what keeps the direction below honest.
//!
//! **The direction is the whole risk.** A canvas edge runs output → input;
//! `deps` says "this node runs *after* those". Get them the wrong way round
//! and every line the person draws means the opposite of what it looks like,
//! in a file that then runs backwards. Nothing about the two shapes says which
//! way is right, so it is asserted here rather than reasoned about at the call
//! site.

use daruda_flow::NodeId;

use super::model::GraphEdge;

/// The dependency a canvas edge from `out_of` to `into` declares.
///
/// The canvas draws `out_of`'s **output** port into `into`'s **input** port,
/// which is the picture of "`into` waits for `out_of`" — so the dep is
/// recorded on `into`, naming `out_of`. The parameter names say the ports
/// rather than "from"/"to", because those two words are what get swapped.
pub(super) fn dep_from_edge(out_of: &NodeId, into: &NodeId) -> GraphEdge {
    GraphEdge {
        from: out_of.clone(),
        to: into.clone(),
    }
}

/// The first drawn edge the file does not already declare, or `None` when the
/// picture and the file agree.
///
/// One at a time on purpose: each becomes a separate write, and the write's
/// reload rebuilds the canvas, so a second difference would be found again on
/// the notify that follows. Answering with all of them would invite a caller
/// to batch writes the reload is about to invalidate.
///
/// Each drawn edge arrives paired with whatever the caller needs to act on it
/// — the canvas's own edge id, in practice. What that is stays the caller's
/// business: this module decides *which* edge, not what to do about it.
pub(super) fn unrecorded<T: Clone>(
    drawn: &[(T, GraphEdge)],
    deps: &[GraphEdge],
) -> Option<(T, GraphEdge)> {
    drawn.iter().find(|(_, edge)| !deps.contains(edge)).cloned()
}

/// The mirror: the first dependency the file declares that is no longer drawn.
///
/// Both directions are needed once a line can be taken away as well as added.
/// While the canvas could only gain edges, "drawn but not declared" was the
/// whole difference; now "declared but not drawn" is a person removing a
/// dependency, and it reads the same picture to say so.
pub(super) fn undrawn<T>(drawn: &[(T, GraphEdge)], deps: &[GraphEdge]) -> Option<GraphEdge> {
    deps.iter()
        .find(|dep| !drawn.iter().any(|(_, edge)| edge == *dep))
        .cloned()
}

#[cfg(test)]
mod tests;
