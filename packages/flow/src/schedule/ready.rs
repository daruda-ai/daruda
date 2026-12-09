//! Which nodes may start now: whose dependencies have all finished, and
//! which of those can run beside each other without sharing a working
//! directory. Separated from the drive loop because the loop only asks for
//! the next wave — deciding what may be in one is a question of its own.
//!
//! # `NOT_IN_THE_FLOW`
//!
//! INVARIANT: an id absent from `flow.nodes` cannot arrive — `LoadedFlow`
//! is the only producer of a `(Flow, FlowGraph)` pair, and `waiting` is
//! that graph's own order. Three sites here still answer for it and answer
//! differently ([`deps_are_done`] ready, [`Reachability::trees`] held,
//! `super::Run::drive` success). Left that way, not unified: if the
//! invariant ever breaks, held is the safe answer and the other two are
//! merely older.

use crate::NodeId;
use crate::graph::FlowGraph;
use crate::lock::CanonicalTree;
use crate::model::{Flow, GateFail, Node, NodeKind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The next set of nodes to run together: ready, in declaration order, at
/// most `parallel` of them, and **no two able to reach one working
/// directory**.
///
/// Two agents editing one directory corrupt each other, so eight nodes in
/// one place still run one at a time. "Could reach", not "works in" — see
/// [`Reachability`]. The unit is a **directory**, so nodes sharing one
/// checkout overlap and leave a `.git` collision to git's own locking.
pub(super) fn take_ready_batch(
    flow: &Flow,
    reach: &Reachability,
    waiting: &mut Vec<NodeId>,
    done: &HashSet<NodeId>,
    parallel: usize,
) -> Batch {
    let mut batch: Vec<NodeId> = Vec::new();
    let mut held: Vec<NodeId> = Vec::new();
    let mut taken_dirs: Vec<CanonicalTree> = Vec::new();
    waiting.retain(|id| {
        if batch.len() >= parallel || !deps_are_done(flow, id, done) {
            return true;
        }
        let Some(dirs) = reach.trees(id) else {
            held.push(id.clone());
            return true;
        };
        if dirs.iter().any(|dir| overlaps(dir, &taken_dirs)) {
            return true;
        }
        taken_dirs.extend(dirs);
        batch.push(id.clone());
        false
    });
    // Order matters: a batch to run is the answer even when something was
    // held, because the held node stays in `waiting` and the next wave asks
    // again. That is the retry, and it needs no loop of its own — which is
    // what keeps a hold from spinning or from sitting on the run's lock.
    if !batch.is_empty() {
        return Batch::Ready(batch);
    }
    if held.is_empty() {
        Batch::Exhausted
    } else {
        Batch::Held(held)
    }
}

/// Why a wave is what it is.
///
/// The empty case is not one answer but two, and only the type keeps a
/// caller from reading "could not start anything" as "there is nothing left
/// to start". The drive loop treats [`Batch::Exhausted`] as the end of the
/// graph — so a held node reported the same way would end the run as a
/// success without having run.
#[derive(Debug)]
pub(super) enum Batch {
    /// Nodes to run now, in declaration order.
    Ready(Vec<NodeId>),
    /// Nothing is ready and nothing is held: every node left is waiting on
    /// a dependency that will never finish. Only a cycle produces that, and
    /// `FlowGraph::build` refuses those — so this is a graph nobody could
    /// have handed us.
    Exhausted,
    /// Nothing could start, and these are why: the scheduler could not
    /// establish which directory they work in, so it does not know whether
    /// running them would collide with anything.
    Held(Vec<NodeId>),
}

/// Every working directory each node could write in, spelled the way the
/// flow spells it — the graph's half of the exclusion answer.
///
/// **Two questions, and only one of them can fail.** Which directories a
/// node reaches is a question about the flow; whether those directories
/// resolve is a question for the filesystem. Answering both in one pass
/// meant the graph half was re-derived once per candidate per wave even
/// though it cannot change, and that asking it at all needed a directory to
/// exist. [`Self::of`] settles the graph half once for the run;
/// [`Self::trees`] asks the filesystem, every wave.
///
/// INVARIANT: the reservation is not just the node's own directory. A
/// gate's `repair` opens a `fix` session and re-derives its `rerun`
/// closure through `drive` (`super::repair`), neither coming back through
/// the batcher — and checking inside `repair` deadlocks, since it runs in
/// the wave's own `join_all`. Reserving the whole set up front is what
/// makes the exclusion hold.
pub(super) struct Reachability(HashMap<NodeId, Vec<PathBuf>>);

impl Reachability {
    /// Once per run, for the caller's worklist — reaching *through* a node
    /// needs no entry of its own.
    ///
    /// A fixpoint, not one hop: a closure member may be a gate itself, and
    /// `rerun_roots_are_ancestors` only ties a root to *its* gate, so a
    /// nested closure can leave the outer one.
    pub(super) fn of(flow: &Flow, graph: &FlowGraph, cwd: &Path, for_nodes: &[NodeId]) -> Self {
        // Once, rather than a linear scan per visit per node: the walk
        // looks up every node it reaches, and it reaches the same ones
        // repeatedly.
        let by_id: HashMap<&NodeId, &Node> = flow.nodes.iter().map(|n| (&n.id, n)).collect();
        Self(
            for_nodes
                .iter()
                .map(|id| (id.clone(), dirs_reached_by(&by_id, graph, cwd, id)))
                .collect(),
        )
    }

    /// The same set, resolved — per wave, not per run: a directory that
    /// will not resolve holds its node for *this* wave and is asked again
    /// in the next, which is the whole retry.
    ///
    /// INVARIANT: unknown is not "different". `None` on any failure, with
    /// no lexical fallback and no partial set. A live directory can fail to
    /// resolve (network timeout, `ELOOP`, a permission change above it), so
    /// two nodes reaching one tree through a symlink would read as
    /// different and share a wave; and a set missing one member excludes
    /// nothing that member would have. `None` too for an id this was not
    /// built for — see [`NOT_IN_THE_FLOW`](self#not_in_the_flow).
    fn trees(&self, id: &NodeId) -> Option<Vec<CanonicalTree>> {
        let mut trees: Vec<CanonicalTree> = Vec::new();
        for dir in self.0.get(id)? {
            push(&mut trees, CanonicalTree::resolve(dir).ok()?);
        }
        Some(trees)
    }
}

/// One node's reservation, unresolved — the fixpoint [`Reachability::of`]
/// runs per node.
///
/// Absolute but not canonicalized: the join is arithmetic on what the flow
/// wrote, and asking the filesystem is [`Reachability::trees`]'s job.
fn dirs_reached_by(
    by_id: &HashMap<&NodeId, &Node>,
    graph: &FlowGraph,
    cwd: &Path,
    id: &NodeId,
) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<NodeId> = HashSet::new();
    let mut queue: Vec<NodeId> = vec![id.clone()];
    while let Some(next) = queue.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        // An id the flow does not declare reaches nothing. See
        // `NOT_IN_THE_FLOW` in the module doc — it cannot arrive.
        let Some(node) = by_id.get(&next) else {
            continue;
        };
        push(&mut dirs, working_dir_of(cwd, node));
        let Some(rerun) = rerun_of(node) else {
            continue;
        };
        // The `fix` session's own directory. `super::repair::run_fix` opens
        // it at the run's root rather than at the gate's, so a gate working
        // in a subdirectory still reaches the root when it repairs — and
        // the flow author cannot narrow that the way they can a node's own
        // `cwd`.
        push(&mut dirs, cwd.to_path_buf());
        queue.extend(
            graph
                .rerun_closure(rerun)
                .into_iter()
                .filter(|member| !seen.contains(member)),
        );
    }
    dirs
}

/// The nodes this node's failure would re-derive, or `None` when its
/// failure re-derives nothing. `rerun` lives on [`GateFail::Repair`], and
/// an agent node's `retry` re-runs only itself.
///
/// `Some(&[])` and `None` are different answers, which is why this is not
/// just a slice: a repair with an empty `rerun` still opens a `fix`
/// session, and that session works somewhere.
///
/// The declared roots, not the closure — the caller expands them, because
/// expanding needs the graph and this needs only the node.
fn rerun_of(node: &Node) -> Option<&[NodeId]> {
    // Spelled out rather than defaulted: a node kind added with a policy
    // that re-derives anything must stop compiling here. A catch-all would
    // instead answer "nothing", quietly narrowing the reservation this
    // whole function exists to widen.
    match &node.kind {
        NodeKind::Command {
            on_fail: GateFail::Repair { rerun, .. },
            ..
        } => Some(rerun),
        NodeKind::Command {
            on_fail: GateFail::Halt,
            ..
        } => None,
        NodeKind::Agent(_) => None,
    }
}

/// Which directory a node works in, as the flow spells it.
///
/// Arithmetic on what was written, deliberately — resolving is
/// [`Reachability::trees`]'s job, and doing it here would put a syscall
/// inside the graph question.
fn working_dir_of(cwd: &Path, node: &Node) -> PathBuf {
    match &node.cwd {
        Some(relative) => cwd.join(relative),
        None => cwd.to_path_buf(),
    }
}

/// Add a directory to a reservation, once. Deduplicating here and again
/// after resolving is not redundant: two spellings differ as written and
/// are one directory once resolved.
fn push<T: PartialEq>(dirs: &mut Vec<T>, dir: T) {
    if !dirs.contains(&dir) {
        dirs.push(dir);
    }
}

/// Whether working in `dir` could touch anything already reserved.
///
/// Containment, not equality, in both directions: a node at the run's root
/// writes in every subdirectory beneath it, and the reservation may be made
/// in either order. [`CanonicalTree`] makes "resolved" a precondition the
/// caller cannot skip; `starts_with` compares components, so `/a/bc` does
/// not contain `/a/b`.
fn overlaps(dir: &CanonicalTree, taken: &[CanonicalTree]) -> bool {
    taken.iter().any(|other| {
        dir.as_path().starts_with(other.as_path()) || other.as_path().starts_with(dir.as_path())
    })
}

/// Whether everything this node waits on has finished.
///
/// A question about the flow, not about the run: `deps` is what the file
/// says, and asking the graph would ask the same thing one indirection
/// away. An id the flow does not declare reads as ready — see
/// [`NOT_IN_THE_FLOW`](self#not_in_the_flow).
pub(crate) fn deps_are_done(flow: &Flow, id: &NodeId, done: &HashSet<NodeId>) -> bool {
    flow.nodes
        .iter()
        .find(|n| &n.id == id)
        .is_none_or(|node| node.deps.iter().all(|dep| done.contains(dep)))
}

#[cfg(test)]
mod tests;
