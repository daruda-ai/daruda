//! Startup settling of the runs a previous process left active.

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;
use daruda_store::tasks::{
    CommitError, ExecutionRef, Lifecycle, ReconcileBlocked, TaskEvent, TaskExecutionSource,
    TaskStore, TasksBook,
};

use super::ReadOnlyCause;

/// Settle every run the previous process left starting or running in a
/// chat: nothing of it survived. A CLI run is its tracker's to settle. A
/// flow run kept its own log, which says how far it got.
/// Reports how it ended; `Err` says why tasks stay read-only.
///
/// A failure handled here ends the pass and clears its marker: only a crash
/// in the middle of it may leave the marker that keeps later starts from
/// reconciling. A record the machine refuses is skipped and reported: the
/// refusal leaves the log as it was, and the other records still need
/// settling.
pub(super) fn reconcile(store: &TaskStore) -> Result<(), ReadOnlyCause> {
    use crate::surface::strings::error;
    let claim = match store.begin_reconcile() {
        Ok(claim) => claim,
        Err(ReconcileBlocked::Unfinished) => {
            report_reconcile(error::tasks_read_only(), None, "tasks.reconcile.unfinished");
            return Err(ReadOnlyCause::UnfinishedReconciliation);
        }
        // No marker was written, so the next start tries again.
        Err(ReconcileBlocked::Io(e)) => {
            report_reconcile(
                error::tasks_settle_failed(),
                Some(&e),
                "tasks.reconcile.begin",
            );
            return Err(ReadOnlyCause::SettleFailed);
        }
    };
    match settle_lost_runs(store) {
        // The runs are settled and the log is sound, so this session writes;
        // only the next start would open read-only on the leftover marker.
        Ok(()) => {
            if let Err(e) = claim.finish() {
                report_reconcile(
                    "Tasks will open read-only on the next start: the settling marker could not be removed".to_string(),
                    Some(&e),
                    "tasks.reconcile.finish",
                );
            }
            Ok(())
        }
        Err(settle) => match claim.abandon() {
            Ok(()) => {
                report_reconcile(
                    error::tasks_settle_failed(),
                    Some(&settle),
                    "tasks.reconcile.io",
                );
                Err(ReadOnlyCause::SettleFailed)
            }
            Err(cleared) => {
                LogWriter::log(
                    ErrorReport::new(error::tasks_settle_marker_stuck())
                        .severity(ErrorSeverity::Error)
                        .from_error(&cleared)
                        .with_context("settle_error", settle.to_string())
                        .at(file!(), line!())
                        .dedup("tasks.reconcile.abandon")
                        .build(),
                );
                Err(ReadOnlyCause::SettleMarkerStuck)
            }
        },
    }
}

/// The task an event settles, for the log.
fn event_exec(event: &TaskEvent) -> String {
    match event {
        TaskEvent::Reconciled { exec, .. }
        | TaskEvent::LaneLost { exec, .. }
        | TaskEvent::Dispatched { exec, .. }
        | TaskEvent::DispatchFailed { exec, .. }
        | TaskEvent::Settled { exec, .. } => exec.task_id.clone(),
        _ => String::new(),
    }
}

#[track_caller]
fn report_reconcile(title: String, error: Option<&dyn std::error::Error>, dedup: &str) {
    let location = std::panic::Location::caller();
    let mut report = ErrorReport::new(title).severity(ErrorSeverity::Error);
    if let Some(error) = error {
        report = report.from_error(error);
    }
    LogWriter::log(
        report
            .at(location.file(), location.line())
            .dedup(dedup)
            .build(),
    );
}

fn settle_lost_runs(store: &TaskStore) -> Result<(), ReconcileBlocked> {
    let (_, book) = store
        .current()
        .map_err(|e| ReconcileBlocked::Io(std::io::Error::other(e)))?;
    let at = chrono::Utc::now();
    let mut events: Vec<TaskEvent> = lost_runs(&book)
        .into_iter()
        .map(|exec| TaskEvent::Reconciled { exec, at })
        .collect();
    events.extend(
        book.records()
            .flat_map(|record| flow_settlement(record, at)),
    );
    settle(store, events)
}

/// The runs a previous process left that no one will ever end.
fn lost_runs(book: &TasksBook) -> Vec<ExecutionRef> {
    book.records()
        .filter(|record| match &record.lifecycle {
            Lifecycle::Preparing { .. } => true,
            Lifecycle::Dispatching { .. } | Lifecycle::Running { .. } => {
                match record.execution.as_ref().map(|run| &run.source) {
                    Some(TaskExecutionSource::ClaudeCli { .. }) => {
                        matches!(record.lifecycle, Lifecycle::Dispatching { .. })
                    }
                    Some(TaskExecutionSource::Flow { .. }) => false,
                    Some(TaskExecutionSource::AgentChat) | None => true,
                }
            }
            _ => false,
        })
        .filter_map(|record| record.current_exec().cloned())
        .collect()
}

/// What a flow task's run log says about a run the last session left
/// starting or running. A run that ended settles the task; one that stalled
/// or was cut short stays running, to be resumed from the Flows panel and
/// settled when it ends; one that never wrote a log never started.
fn flow_settlement(
    record: &daruda_store::tasks::TaskRecord,
    at: chrono::DateTime<chrono::Utc>,
) -> Vec<TaskEvent> {
    let (Some(exec), Some(run)) = (record.current_exec(), record.execution.as_ref()) else {
        return Vec::new();
    };
    let Some(run_dir) = super::flow_tasks::task_run_dir(run) else {
        return Vec::new();
    };
    let dispatching = match &record.lifecycle {
        Lifecycle::Dispatching { .. } => true,
        Lifecycle::Running { .. } => false,
        _ => return Vec::new(),
    };
    let reconciled = || {
        vec![TaskEvent::Reconciled {
            exec: exec.clone(),
            at,
        }]
    };
    if !run.cwd.is_dir() {
        return if dispatching {
            reconciled()
        } else {
            vec![TaskEvent::LaneLost {
                exec: exec.clone(),
                at,
            }]
        };
    }
    if !daruda_flow::run_log::reader::started(&run_dir) {
        return reconciled();
    }
    let mut events = Vec::new();
    if dispatching {
        events.push(TaskEvent::Dispatched {
            exec: exec.clone(),
            session_id: None,
            at,
        });
    }
    let end = daruda_flow::run_log::reader::inspect(&run_dir)
        .ok()
        .flatten()
        .and_then(|inspection| inspection.end);
    if let Some(end) = end {
        let report =
            super::result_io::read_report(&run_dir.join(daruda_flow::record::RUN_REPORT_FILE));
        // The log holds a start, since `started` above found it.
        events.extend(super::flow_tasks::task_end(
            &end,
            false,
            true,
            report,
            exec.clone(),
            at,
        ));
    }
    events
}

fn settle(store: &TaskStore, events: Vec<TaskEvent>) -> Result<(), ReconcileBlocked> {
    for event in events {
        let exec = event_exec(&event);
        match smol::block_on(store.propose(event)) {
            Ok(_) => {}
            Err(CommitError::Rejected(rejected)) => LogWriter::log(
                ErrorReport::new("A task the last session left running could not be settled and was left as recorded")
                    .severity(ErrorSeverity::Warning)
                    .from_error(&rejected)
                    .with_context("task", exec)
                    .at(file!(), line!())
                    .dedup("tasks.reconcile.rejected")
                    .build(),
            ),
            Err(e) => return Err(ReconcileBlocked::Io(std::io::Error::other(e))),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
