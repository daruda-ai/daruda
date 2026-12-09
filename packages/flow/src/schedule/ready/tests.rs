use super::*;
use crate::graph::FlowGraph;
use crate::parse::parse_flow_file;
use crate::resolve::resolve;

/// One node in a fixture. Named rather than a tuple because four
/// positional fields, two of them slices, read as noise at the call
/// site — and clippy says the same.
struct N {
    id: &'static str,
    deps: &'static [&'static str],
    cwd: &'static str,
    /// `None` repairs nothing; `Some(&[])` repairs but re-derives
    /// nothing — and still opens a `fix` session.
    rerun: Option<&'static [&'static str]>,
}

/// The common shape: no deps, no repair.
fn plain(id: &'static str, cwd: &'static str) -> N {
    N {
        id,
        deps: &[],
        cwd,
        rerun: None,
    }
}

/// A flow of command nodes, each with its own `cwd` and an optional
/// repair policy. Command nodes only: `rerun` lives on
/// `GateFail::Repair`, which is the gate policy, so an agent node could
/// not carry one.
fn flow_of(spec: &[N]) -> crate::model::Flow {
    let mut text = String::from("version: 1\ndefaults:\n  parallel: 4\nnodes:\n");
    for N {
        id,
        deps,
        cwd,
        rerun,
    } in spec
    {
        text.push_str(&format!(
            "  - id: {id}\n    kind: command\n    run: \"true\"\n    cwd: {cwd}\n"
        ));
        if !deps.is_empty() {
            text.push_str(&format!("    deps: [{}]\n", deps.join(", ")));
        }
        if let Some(rerun) = rerun {
            text.push_str("    on_fail:\n      repair:\n        fix: fix {{attempts}}\n");
            if !rerun.is_empty() {
                text.push_str(&format!("        rerun: [{}]\n", rerun.join(", ")));
            }
            text.push_str("        max_attempts: 2\n        wait: 0s\n");
        }
    }
    resolve(parse_flow_file(&text).expect("parses"), None).expect("resolves")
}

/// The directories a node may name here. Made for real, because
/// resolution asks the filesystem and a missing one is a different
/// answer — `missing` is the one deliberately absent.
const DIRS: [&str; 3] = ["a", "b", "c"];

/// What a node reserves, as names — no filesystem, which is the point
/// of `Reachability::of` being separate from resolving it.
fn reserved_by(flow: &crate::model::Flow, id: &str) -> Vec<String> {
    let graph = FlowGraph::build(flow).expect("acyclic");
    let root = Path::new("/run");
    let mut names: Vec<String> = Reachability::of(flow, &graph, root, &[NodeId::from(id)])
        .0
        .remove(&NodeId::from(id))
        .expect("every node in the flow has a reservation")
        .iter()
        .map(|dir| {
            dir.strip_prefix(root).map_or_else(
                |_| dir.display().to_string(),
                |rel| rel.display().to_string(),
            )
        })
        .map(|name| {
            if name.is_empty() {
                ".".to_string()
            } else {
                name
            }
        })
        .collect();
    names.sort();
    names
}

fn batch_of(flow: &crate::model::Flow, waiting: &[&str], done: &[&str]) -> Batch {
    let dir = tempfile::tempdir().expect("tempdir");
    for sub in DIRS {
        std::fs::create_dir_all(dir.path().join(sub)).expect("mkdir");
    }
    let graph = FlowGraph::build(flow).expect("acyclic");
    let mut waiting: Vec<NodeId> = waiting.iter().map(|s| NodeId::from(*s)).collect();
    let done: HashSet<NodeId> = done.iter().map(|s| NodeId::from(*s)).collect();
    // The worklist, the way `run_flow` builds it before the wave loop.
    let reach = Reachability::of(flow, &graph, dir.path(), &waiting);
    take_ready_batch(flow, &reach, &mut waiting, &done, flow.parallel)
}

/// The ids a batch would run, for a test that only cares about those.
fn ready(batch: Batch) -> Vec<NodeId> {
    match batch {
        Batch::Ready(ids) => ids,
        other => panic!("expected a batch to run, got {other:?}"),
    }
}

/// The reservation is the whole point: a gate that could re-derive a
/// node in `b` must not share a wave with a node working in `b`, even
/// though the gate itself works in `a`.
#[test]
fn a_gate_reserves_the_directories_its_repair_could_re_derive() {
    //  helper(b) --> gate(a, rerun: [helper])
    //  other(b)                                  (independent)
    let flow = flow_of(&[
        plain("helper", "b"),
        N {
            id: "gate",
            deps: &["helper"],
            cwd: "a",
            rerun: Some(&["helper"]),
        },
        plain("other", "b"),
    ]);
    let batch = ready(batch_of(&flow, &["gate", "other"], &["helper"]));
    assert_eq!(
        batch,
        vec![NodeId::from("gate")],
        "the gate's repair could write in `b`, so `other` must wait"
    );
}

/// **The reservation itself, with no filesystem in the question.** The
/// siblings below check that the batcher acts on it; this checks it is
/// right, including the two parts a wave test shows only indirectly —
/// the fixpoint continuing through a nested gate, and a repair
/// reserving the run's root that no node named.
#[test]
fn a_reservation_is_the_fixpoint_over_repairs_plus_the_root_they_repair_in() {
    //  side(c) --> inner(a, rerun: [side]) --> outer(b, rerun: [inner])
    let flow = flow_of(&[
        plain("side", "c"),
        N {
            id: "inner",
            deps: &["side"],
            cwd: "a",
            rerun: Some(&["side"]),
        },
        N {
            id: "outer",
            deps: &["inner"],
            cwd: "b",
            rerun: Some(&["inner"]),
        },
    ]);

    // One hop from `outer` is `rerun_closure([inner])` — inner and its
    // descendants, so `a` and `b`. `c` is in only because inner is
    // itself a gate and its own `rerun` names side: the hop the
    // fixpoint takes and a single pass does not.
    assert_eq!(
        reserved_by(&flow, "outer"),
        vec![".", "a", "b", "c"],
        "the fixpoint stopped at outer's own closure"
    );
    assert_eq!(
        reserved_by(&flow, "side"),
        vec!["c"],
        "no repair, so no closure and no root — a reservation must not \
             grow into the whole graph"
    );
}

/// **The second deduplication earns its place.** `PathBuf` compares
/// `Components`, which drops `CurDir`, so `a` and `./a` are one entry
/// before anything resolves — but `a/../a` keeps its `ParentDir` and
/// only the filesystem folds it. Goes through `trees`, which the
/// sibling tests do not.
#[test]
fn resolving_folds_two_spellings_the_written_form_kept_apart() {
    //  gate(a, rerun: [helper]) --> helper(a/../a), which is `a`
    let flow = flow_of(&[
        plain("helper", "a/../a"),
        N {
            id: "gate",
            deps: &["helper"],
            cwd: "a",
            rerun: Some(&["helper"]),
        },
    ]);
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("a")).expect("mkdir");
    let gate = NodeId::from("gate");
    let reach = Reachability::of(
        &flow,
        &FlowGraph::build(&flow).expect("acyclic"),
        dir.path(),
        std::slice::from_ref(&gate),
    );

    assert_eq!(
        reach.0[&gate].len(),
        3,
        "as written the three are distinct: {:?}",
        reach.0[&gate]
    );
    let trees = reach.trees(&gate).expect("every directory resolves");
    assert_eq!(
        trees.len(),
        2,
        "`a` and `a/../a` are one directory, leaving it and the root: {trees:?}"
    );
}

/// One hop is not enough. A member of the gate's own closure may be a
/// gate itself, and `rerun_roots_are_ancestors` only asks that a root
/// be an ancestor of *its* gate — so the nested closure can leave the
/// outer one.
#[test]
fn a_nested_gates_rerun_is_reserved_too() {
    //  deep(c) --> inner(a, rerun: [deep]) --> outer(a, rerun: [inner])
    //  other(c)                                       (independent)
    let flow = flow_of(&[
        plain("deep", "c"),
        N {
            id: "inner",
            deps: &["deep"],
            cwd: "a",
            rerun: Some(&["deep"]),
        },
        N {
            id: "outer",
            deps: &["inner"],
            cwd: "a",
            rerun: Some(&["inner"]),
        },
        plain("other", "c"),
    ]);
    let batch = ready(batch_of(&flow, &["outer", "other"], &["deep", "inner"]));
    assert_eq!(
        batch,
        vec![NodeId::from("outer")],
        "outer's repair re-derives inner, whose own repair reaches `c`"
    );
}

/// A node at the root can write in every subdirectory under it, so
/// "the same place" is containment and not string equality. The
/// neighbouring `working_dirs` module states the same thing about
/// locks: a holder of the root and a holder of `sub/` do not exclude
/// each other, and both write to `sub/`.
#[test]
fn a_node_at_the_root_does_not_share_a_wave_with_one_below_it() {
    let flow = flow_of(&[plain("root", "."), plain("under", "a")]);
    assert_eq!(
        ready(batch_of(&flow, &["root", "under"], &[])),
        vec![NodeId::from("root")],
        "the root node can write in `a`, so `under` must wait"
    );
}

/// A gate's `fix` session runs at the run's own root, whatever
/// directory the gate itself works in — so the root is part of what a
/// repair could write in, and a node working there cannot share the
/// wave.
#[test]
fn a_gate_reserves_the_root_its_fix_session_runs_in() {
    //  gate(a, repair) — its fix runs at the root
    //  other()        — works at the root itself
    let flow = flow_of(&[
        N {
            id: "gate",
            deps: &[],
            cwd: "a",
            rerun: Some(&[]),
        },
        plain("other", "."),
    ]);
    assert_eq!(
        ready(batch_of(&flow, &["gate", "other"], &[])),
        vec![NodeId::from("gate")],
        "the fix session works at the root, so `other` must wait"
    );
}

/// A node with no repair policy reserves its own directory and nothing
/// else — the reservation must not become "the whole graph".
#[test]
fn a_node_with_no_repair_reserves_only_its_own_directory() {
    let flow = flow_of(&[plain("left", "a"), plain("right", "b")]);
    let batch = ready(batch_of(&flow, &["left", "right"], &[]));
    assert_eq!(
        batch,
        vec![NodeId::from("left"), NodeId::from("right")],
        "two plain nodes in different directories still overlap"
    );
}

/// A directory the filesystem cannot resolve is not a directory the
/// batch may guess about: the node is held, not treated as working
/// somewhere of its own.
#[test]
fn a_directory_that_cannot_be_resolved_holds_the_node() {
    let flow = flow_of(&[plain("lonely", "missing")]);
    match batch_of(&flow, &["lonely"], &[]) {
        Batch::Held(ids) => assert_eq!(ids, vec![NodeId::from("lonely")]),
        other => panic!("an unresolvable directory must hold, got {other:?}"),
    }
}

/// A hold does not stop a wave that has other work: the held node stays
/// in `waiting`, so the next wave asks again. That is the retry, and it
/// is why no hold loop is needed.
#[test]
fn a_held_node_leaves_the_rest_of_the_wave_alone() {
    let flow = flow_of(&[plain("lonely", "missing"), plain("fine", "a")]);
    assert_eq!(
        ready(batch_of(&flow, &["lonely", "fine"], &[])),
        vec![NodeId::from("fine")],
        "the resolvable node still runs"
    );
}

/// Nothing ready and nothing held is the end of the graph, which is a
/// different answer from "could not start anything".
#[test]
fn a_graph_with_nothing_left_is_exhausted_not_held() {
    let flow = flow_of(&[
        plain("first", "a"),
        N {
            id: "second",
            deps: &["first"],
            cwd: "b",
            rerun: None,
        },
    ]);
    match batch_of(&flow, &["second"], &[]) {
        Batch::Exhausted => {}
        other => panic!("a dependency nobody will finish is exhaustion, got {other:?}"),
    }
}

/// Two gates naming each other is a flow `crate::validate` refuses,
/// but the scheduler must not hang on one — the fixpoint is bounded by
/// the node set, not by the graph being well-formed.
#[test]
fn gates_that_rerun_each_other_terminate() {
    let flow = flow_of(&[
        N {
            id: "first",
            deps: &[],
            cwd: "a",
            rerun: Some(&["second"]),
        },
        N {
            id: "second",
            deps: &[],
            cwd: "b",
            rerun: Some(&["first"]),
        },
    ]);
    let batch = ready(batch_of(&flow, &["first", "second"], &[]));
    assert_eq!(
        batch,
        vec![NodeId::from("first")],
        "each names the other, so one reservation covers both directories"
    );
}
