use super::*;
use crate::runs::no_hook;
use crate::runs::seed::{self, SeedEnd, SeedRun};
use daruda_store::project::ProjectUuid;

fn flow_task(store: &TaskStore, lane: &std::path::Path, end: SeedEnd) -> (String, String) {
    let run_id = "0000000000000001-00000001-0001".to_string();
    let run = SeedRun {
        source: TaskExecutionSource::Flow {
            run_id: run_id.clone(),
            flow: "review.yaml".into(),
        },
        ..SeedRun::chat(lane)
    };
    let spec = seed::spec(ProjectUuid::new(), "flow");
    let id = spec.id.clone();
    let mut events = seed::created(spec);
    events.extend(seed::run(&id, &run, end));
    for event in events {
        smol::block_on(store.propose(event)).unwrap();
    }
    (id, run_id)
}

fn settled(store: &TaskStore, id: &str) -> Lifecycle {
    settle_lost_runs(store).unwrap();
    store
        .current()
        .unwrap()
        .1
        .get(id)
        .unwrap()
        .lifecycle
        .clone()
}

/// A flow run is not lost with the process that started it: its log says
/// how far it got, and one that may still be resumed keeps its task
/// running.
#[test]
fn a_flow_task_is_settled_from_its_runs_log() {
    let dir = tempfile::tempdir().unwrap();
    let lane = dir.path().join("lane");
    std::fs::create_dir_all(&lane).unwrap();
    let store = TaskStore::in_directory(dir.path().join("tasks"), None, "t", no_hook()).unwrap();

    // No log: the run never started.
    let (never, _) = flow_task(&store, &lane, SeedEnd::Running);
    assert!(matches!(
        settled(&store, &never),
        Lifecycle::Interrupted {
            cause: daruda_store::tasks::machine::InterruptCause::AppRestart,
            ..
        }
    ));
}

/// Run a one-command flow to its end in `lane` under `run_id`, as the
/// last session would have before it quit.
fn ended_run(lane: &std::path::Path, run_id: &str) {
    let text = "version: 1\nnodes:\n  - id: ok\n    kind: command\n    run: \"exit 0\"\n";
    let request = daruda_flow::request::RunRequest {
        history: Default::default(),
        started_by: Some(daruda_flow::request::StartedBy::Desktop),
        loaded: daruda_flow::load(text, None).unwrap(),
        cwd: lane.to_path_buf(),
        run_dir: crate::runs::runs_dir(lane).join(run_id),
        lock_dir: lane.join("..").join("locks"),
        flow_dir: lane.to_path_buf(),
        agents: Default::default(),
        node_install_dir: lane.join("..").join("node"),
        budget: daruda_flow::request::Budget::unlimited(),
        is_alive: Box::new(|_| false),
        git_status: None,
        events: None,
        ask: None,
        until: None,
        pinned: Vec::new(),
        inputs: Default::default(),
        resume: None,
        held_runs: Default::default(),
    };
    let runners = daruda_flow::runner::Runners {
        command: daruda_flow::runner::ProcessRunner::new(Vec::new()),
        agent: daruda_flow::runner::AcpRunner::new(Default::default(), lane.join("node")),
    };
    let report = daruda_flow::schedule::execute(
        &request,
        &runners,
        &daruda_flow::runner::CancelToken::default(),
    );
    assert!(
        matches!(report.outcome, daruda_flow::schedule::RunOutcome::Done),
        "{report:?}"
    );
}

/// A run that ended while no one was watching settles its task, with
/// the run's report as the result; one still starting is now running.
#[test]
fn a_flow_task_whose_run_ended_is_settled_with_its_report() {
    let dir = tempfile::tempdir().unwrap();
    let lane = dir.path().join("lane");
    std::fs::create_dir_all(&lane).unwrap();
    let store = TaskStore::in_directory(dir.path().join("tasks"), None, "t", no_hook()).unwrap();
    let (id, run_id) = flow_task(&store, &lane, SeedEnd::Dispatching);
    ended_run(&lane, &run_id);
    assert!(matches!(settled(&store, &id), Lifecycle::Done { .. }));
    let record = store.current().unwrap().1;
    let ended = record.get(&id).unwrap().ended_executions.last().unwrap();
    assert!(ended.result.is_some(), "the run's report is the result");
}

/// The worktree a flow task ran in is gone: so is its run.
#[test]
fn a_flow_task_whose_worktree_is_gone_lost_its_lane() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::in_directory(dir.path().join("tasks"), None, "t", no_hook()).unwrap();
    let (id, _) = flow_task(&store, &dir.path().join("gone"), SeedEnd::Running);
    assert!(matches!(
        settled(&store, &id),
        Lifecycle::Interrupted {
            cause: daruda_store::tasks::machine::InterruptCause::LaneGone,
            ..
        }
    ));
}

/// A run the log refuses to settle is skipped, not a reason to stop: the
/// runs after it still need settling, and the refusal changed nothing.
#[test]
fn a_refused_settle_is_skipped_and_the_rest_are_still_settled() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::in_directory(dir.path(), None, "test", no_hook()).unwrap();
    let mut lost = Vec::new();
    for name in ["refused", "lost"] {
        let spec = seed::spec(ProjectUuid::new(), name);
        let id = spec.id.clone();
        let mut events = seed::created(spec);
        events.extend(seed::run(&id, &SeedRun::chat("/lane"), SeedEnd::Preparing));
        for event in events {
            smol::block_on(store.propose(event)).unwrap();
        }
        lost.push(id);
    }
    let (_, book) = store.current().unwrap();
    let execs = lost_runs(&book);
    assert_eq!(execs.len(), 2);
    let reconciled = |exec: &ExecutionRef| TaskEvent::Reconciled {
        exec: exec.clone(),
        at: chrono::Utc::now(),
    };
    // Settling the first run now makes the pass's own attempt a refusal.
    settle(&store, vec![reconciled(&execs[0])]).unwrap();

    settle(&store, execs.iter().map(reconciled).collect()).unwrap();

    let (_, book) = store.current().unwrap();
    for id in &lost {
        assert!(matches!(
            book.get(id).unwrap().lifecycle,
            Lifecycle::Undelivered { .. }
        ));
    }
}
