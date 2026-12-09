use super::*;
use daruda_store::terminal_sessions::{TerminalContext, TerminalEndReason};

#[test]
fn draining_the_writer_preserves_order_and_context_without_a_task() {
    let directory = tempfile::tempdir().unwrap();
    let terminal = TerminalId::parse("terminal-a").unwrap();
    let context = TerminalContext {
        workspace: daruda_store::project::WorkspaceUuid::new(),
        lane: None,
        account: None,
        cwd: Some(PathBuf::from("/work")),
    };
    let (writer, receiver) = Writer::channel();
    writer.record(
        terminal.clone(),
        SessionEvent::Context {
            context: context.clone(),
        },
    );
    writer.record(
        terminal.clone(),
        SessionEvent::TerminalClosed {
            reason: TerminalEndReason::TerminalExited,
            at: chrono::Utc::now(),
        },
    );
    writer.record(
        terminal.clone(),
        SessionEvent::TerminalClosed {
            reason: TerminalEndReason::PaneClosed,
            at: chrono::Utc::now(),
        },
    );
    drop(writer);
    smol::block_on(consume(directory.path().to_path_buf(), receiver));
    let history = daruda_agent::hooks::history::read(directory.path(), &terminal).unwrap();
    assert_eq!(history.context, Some(context));
    assert!(history.terminal_is_closed());
    assert!(history.executions.is_empty());
}

#[test]
fn a_flush_waits_for_durable_writes_and_reports_a_failed_record() {
    let directory = tempfile::tempdir().unwrap();
    let terminal = TerminalId::parse("terminal-a").unwrap();
    let (writer, receiver) = Writer::channel();
    let path = directory.path().to_path_buf();
    let worker = std::thread::spawn(move || smol::block_on(consume(path, receiver)));
    writer.record(
        terminal.clone(),
        SessionEvent::TerminalClosed {
            reason: TerminalEndReason::PaneClosed,
            at: chrono::Utc::now(),
        },
    );
    assert!(writer.flush(std::time::Instant::now() + std::time::Duration::from_secs(5)));
    assert!(
        daruda_agent::hooks::history::read(directory.path(), &terminal)
            .unwrap()
            .terminal_is_closed()
    );
    drop(writer);
    worker.join().unwrap();

    let blocked = directory.path().join("blocked");
    std::fs::write(&blocked, b"not a directory").unwrap();
    let (writer, receiver) = Writer::channel();
    let worker = std::thread::spawn(move || smol::block_on(consume(blocked, receiver)));
    writer.record(
        terminal,
        SessionEvent::TerminalClosed {
            reason: TerminalEndReason::PaneClosed,
            at: chrono::Utc::now(),
        },
    );
    assert!(!writer.flush(std::time::Instant::now() + std::time::Duration::from_secs(5)));
    drop(writer);
    worker.join().unwrap();
}
