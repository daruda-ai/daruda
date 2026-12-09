use super::*;
use crate::runner::CancelToken;
use std::path::Path;
use std::time::Duration;

/// The owned half of a `RunContext`, which borrows everything. Node id
/// and attempt are fixed so the env test can assert on their text.
struct Fixture {
    node: crate::NodeId,
    cwd: PathBuf,
    run_dir: PathBuf,
    log_dir: PathBuf,
    cancel: CancelToken,
    timeout: Duration,
}

impl Fixture {
    fn new(dir: &Path) -> Self {
        let run_dir = dir.join("run");
        Self {
            node: "gate".into(),
            cwd: dir.to_path_buf(),
            log_dir: run_dir.join("logs"),
            run_dir,
            cancel: CancelToken::default(),
            timeout: Duration::from_secs(30),
        }
    }

    fn context(&self) -> RunContext<'_> {
        RunContext {
            session: None,
            // A command runs once; there is no turn to spend.
            max_turns: 1,
            node_id: &self.node,
            attempt: 1,
            started_at: std::time::SystemTime::now(),
            cwd: &self.cwd,
            run_dir: &self.run_dir,
            log_dir: &self.log_dir,
            output: None,
            contract: None,
            evidence_seq: 1,
            timeout: self.timeout,
            permission: crate::runner::Permission::Deny,
            cancel: &self.cancel,
            // A command node owes no file, so nothing here can ask for
            // another turn.
            reserve_extra_turn: &|| false,
            spawned: &|_| {},
        }
    }

    fn run(&self, runner: &ProcessRunner, line: &str) -> RunResult {
        smol::block_on(runner.run_command(&self.context(), line))
    }
}

fn run_command_in(dir: &Path, line: &str) -> RunResult {
    Fixture::new(dir).run(&ProcessRunner::new(Vec::new()), line)
}

fn read_log(result: &RunResult) -> String {
    std::fs::read_to_string(&result.artifacts[0]).expect("the log was written")
}

/// A shell line that records the pid of a *grandchild* — the process a
/// `child.kill()` would leave behind — and then blocks for far longer
/// than any test would wait.
#[cfg(unix)]
fn long_running_tree(pid_file: &Path) -> String {
    let pid_file =
        daruda_core::shell::quote::quote_path(pid_file, daruda_core::shell::Shell::Posix);
    let child = daruda_core::shell::single_quote_posix(&format!("echo $$ > {pid_file}; sleep 30"));
    format!("{SHELL} -c {child} & wait")
}

#[cfg(unix)]
use daruda_core::process::is_alive as process_is_alive;

/// The kill is asynchronous and the grandchild is reparented before it
/// is reaped, so "gone" is a bounded wait rather than an instant.
#[cfg(unix)]
fn wait_until_gone(pid: u32) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if !process_is_alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[cfg(unix)]
fn grandchild_pid(pid_file: &Path) -> u32 {
    // The shell writes the pid before sleeping, but the write races the
    // parent's timeout on a loaded machine.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = std::fs::read_to_string(pid_file)
            && let Ok(pid) = text.trim().parse()
        {
            return pid;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the grandchild never recorded itself"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The gate's whole contract: exit 0 passes, anything else fails with
/// the code, and either way the output is on disk for a repair to read.
#[test]
fn a_failing_command_reports_its_code_and_leaves_its_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    let result = run_command_in(dir.path(), "echo out; echo err >&2; exit 3");

    assert_eq!(result.outcome, Err(NodeFailure::Exit { code: Some(3) }));
    let log = read_log(&result);
    // One file, both streams: a repair prompt reads one path, and the
    // interleaving is what a person would have seen in a terminal.
    assert!(log.contains("out"), "{log}");
    assert!(log.contains("err"), "{log}");
}

/// The record wants the log of a passing gate too — a gate that passed
/// for the wrong reason is only visible in what it printed.
#[test]
fn a_command_that_exits_zero_passes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let result = run_command_in(dir.path(), "echo fine");

    assert_eq!(result.outcome, Ok(()));
    assert!(read_log(&result).contains("fine"));
    assert_eq!(result.usage, None, "a command is not a session");
}

/// The artifact name is the archive's and `run.md`'s key, so it is part
/// of the contract rather than an implementation detail.
#[test]
fn the_log_is_named_for_its_node_attempt_and_evidence() {
    let dir = tempfile::tempdir().expect("tempdir");
    let result = run_command_in(dir.path(), "true");

    let name = result.artifacts[0]
        .file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned();
    assert_eq!(name, "gate.attempt-1.evidence-1.log");
}

/// `run` is a shell line, not an argv — the design's flagship gate is
/// `grep -q '^VERDICT: PASS' …`, which needs quoting and a pipe to work.
#[test]
fn a_command_is_a_shell_line_not_an_argv() {
    let dir = tempfile::tempdir().expect("tempdir");
    let result = run_command_in(dir.path(), "printf 'a\\nb\\n' | grep -q '^b'");
    assert_eq!(result.outcome, Ok(()));
}

/// The node's `cwd`, not the process's — a flow runs in a lane the host
/// chose, and a command that resolves paths against the wrong root would
/// silently read a different tree.
#[test]
fn a_command_runs_in_the_nodes_working_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("marker"), "x").expect("marker");

    let result = run_command_in(dir.path(), "test -f marker");
    assert_eq!(result.outcome, Ok(()));
}

/// The timeout must kill the whole tree, not just the shell. Returning
/// quickly proves nothing — killing `sh` alone does that too while the
/// real work (a build, a test runner) keeps going.
#[cfg(unix)]
#[test]
fn a_command_over_its_timeout_kills_its_children_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("child ' $USER `echo expanded`.pid");
    let mut fixture = Fixture::new(dir.path());
    fixture.timeout = Duration::from_millis(200);

    let result = fixture.run(
        &ProcessRunner::new(Vec::new()),
        &long_running_tree(&pid_file),
    );
    assert!(
        matches!(result.outcome, Err(NodeFailure::Timeout { .. })),
        "{:?}",
        result.outcome
    );

    let pid = grandchild_pid(&pid_file);
    assert!(wait_until_gone(pid), "the grandchild outlived its node");
}

/// A cancel mid-command stops it for the same reason a timeout does, and
/// reports the stop rather than a spurious exit code. It has to reach
/// the grandchild too, for the same reason.
#[cfg(unix)]
#[test]
fn a_canceled_command_stops_without_inventing_an_exit_code() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("child ' $USER `echo expanded`.pid");
    let fixture = Fixture::new(dir.path());

    let cancel = fixture.cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        cancel.cancel();
    });

    let result = fixture.run(
        &ProcessRunner::new(Vec::new()),
        &long_running_tree(&pid_file),
    );
    assert!(
        !matches!(result.outcome, Err(NodeFailure::Exit { .. })),
        "a stop is not an exit status: {:?}",
        result.outcome
    );
    assert!(
        !matches!(result.outcome, Err(NodeFailure::Timeout { .. })),
        "a user stop must not read as a timeout: {:?}",
        result.outcome
    );

    let pid = grandchild_pid(&pid_file);
    assert!(wait_until_gone(pid), "the grandchild outlived the cancel");
}

/// The app quitting ends a command's whole tree, as a stop does: nothing
/// it started may outlive the app that started it.
#[cfg(unix)]
#[test]
fn a_quit_ends_the_command_tree() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("child ' $USER `echo expanded`.pid");
    let fixture = Fixture::new(dir.path());

    let cancel = fixture.cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        cancel.shut_down();
    });

    fixture.run(
        &ProcessRunner::new(Vec::new()),
        &long_running_tree(&pid_file),
    );

    let pid = grandchild_pid(&pid_file);
    assert!(wait_until_gone(pid), "the grandchild outlived the quit");
}

/// The group is reported while it runs, led by the shell itself, so a
/// resume after a crash knows which group to end.
#[cfg(unix)]
#[test]
fn a_command_reports_the_group_it_started() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("leader ' $USER `echo expanded`.pid");
    let fixture = Fixture::new(dir.path());

    let line = format!(
        "echo $$ > {}",
        daruda_core::shell::quote::quote_path(&pid_file, daruda_core::shell::Shell::Posix)
    );
    let reported = std::cell::Cell::new(None);
    let ctx = RunContext {
        session: None,
        spawned: &|group| reported.set(Some(group)),
        ..fixture.context()
    };
    let result = smol::block_on(ProcessRunner::new(Vec::new()).run_command(&ctx, &line));

    assert_eq!(result.outcome, Ok(()));
    let group = reported.get().expect("the group was reported");
    assert_eq!(
        group.leader,
        grandchild_pid(&pid_file),
        "not the shell's group"
    );
}

/// A node's script gets three variables to orient itself by. Without
/// them a gate cannot find the outputs it is meant to check.
#[test]
fn a_command_is_told_which_run_node_and_attempt_it_is() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node_id = process_env::FLOW_NODE_ID.name();
    let attempt = process_env::FLOW_ATTEMPT.name();
    let run_dir = process_env::FLOW_RUN_DIR.name();
    let result = run_command_in(
        dir.path(),
        &format!("echo \"${node_id} ${attempt} ${run_dir}\""),
    );

    let log = read_log(&result);
    assert!(log.contains("gate 1"), "{log}");
    assert!(
        log.contains(&dir.path().join("run").display().to_string()),
        "{log}"
    );
}

/// Flow files are committed and shared, so the credentials the ACP path
/// strips must not survive into a shell any flow author can write.
///
/// The stripped name is one cargo already set in this process, because
/// `std::env::set_var` is unsafe in edition 2024 and racing it against
/// the spawns the rest of this suite does is exactly the hazard that
/// made it unsafe.
#[test]
fn a_command_cannot_see_the_credentials_the_acp_path_strips() {
    let inherited = "CARGO_PKG_NAME";
    assert!(
        std::env::var_os(inherited).is_some(),
        "this test is only meaningful when {inherited} is actually inherited"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let runner = ProcessRunner::new(vec![inherited.to_string()]);
    let result = Fixture::new(dir.path()).run(&runner, &format!("echo \"[${inherited}]\""));

    assert!(read_log(&result).contains("[]"), "{}", read_log(&result));
}

/// …but everything else is inherited, because a gate that cannot see
/// `PATH` or `HOME` simply does not run.
#[test]
fn a_command_still_inherits_the_environment_it_needs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let runner = ProcessRunner::new(vec!["CARGO_PKG_NAME".to_string()]);
    let result = Fixture::new(dir.path()).run(&runner, "echo \"[$PATH]\"");

    let log = read_log(&result);
    assert!(
        !log.contains("[]"),
        "stripping one name emptied the rest: {log}"
    );
}
