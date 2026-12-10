//! The background ACP connect and event pump for one agent-chat pane, and
//! what a pane does when that stream ends. Pre-connect refusals live in
//! [`gates`]; the background task and its event pump in [`session`].

mod gates;
mod session;

use super::runtime_prep_phase;
use crate::surface::strings as s;
use crate::workspace::Workspace;
use crate::workspace::main_area::pane_tree::PaneId;
use daruda_acp::NodeProgress;
use daruda_acp::preparation::PreparationCancellation;
use daruda_chat::view::AgentSessionStatus;
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::project::PaneCwd;
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::Context;
use session::ConnectJob;

impl Workspace {
    /// Open the live ACP session for an already-pushed pane and store the
    /// event-pump task on its view; closing the pane drops both. `resume`
    /// carries the persisted session id: `Some` branches `session/load`,
    /// `None` starts `session/new`. Only best-effort resumes may retry fresh.
    pub(in crate::workspace) fn connect_agent_chat(
        &mut self,
        pane_id: PaneId,
        cwd: PaneCwd,
        resume: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_claimed_cli_resume(pane_id, resume.as_deref(), cx) {
            return;
        }
        #[cfg(test)]
        if self.connect_test_double(pane_id, cx) {
            return;
        }
        let read_only = self
            .agent_chat_view(pane_id)
            .and_then(|view| view.read(cx).load_intent())
            .is_some();
        let exact_flow = self
            .main_area
            .pane(pane_id)
            .and_then(|pane| pane.agent_chat_content())
            .is_some_and(|chat| chat.restore.requires_exact());
        let strict_restore = resume.is_some() && self.requires_exact_resume(pane_id, cx);
        if self.refuse_sessionless_connect(pane_id, read_only, exact_flow, resume.is_some(), cx)
            || self.refuse_missing_task_identity(pane_id, strict_restore, cx)
        {
            return;
        }

        // A capture draws the pane as it stands and quits: connecting would
        // install the adapter and start the agent under the developer's
        // login for a picture taken before either finishes.
        if crate::startup::capturing() {
            return;
        }

        let Some(mut plan) = self.prepare_agent_chat_connection(pane_id, &cwd, cx) else {
            self.fail_agent_chat_start(
                pane_id,
                daruda_store::tasks::machine::StartFailure::ConnectUnavailable,
                cx,
            );
            return;
        };
        if read_only {
            plan.initial_model = None;
            plan.initial_modes.clear();
        }
        log_launch_command(&plan.launch_spec);

        let (progress_tx, progress_rx) = unbounded::<NodeProgress>();
        let cancellation = PreparationCancellation::default();
        let cancel_on_drop = cancellation.cancel_on_drop();
        spawn_runtime_progress_drain(pane_id, progress_rx, cancellation.clone(), cx);
        let job = ConnectJob {
            pane_id,
            plan,
            resume,
            strict_restore,
            retry_cwd: cwd,
            progress_tx,
            cancellation,
            cancel_on_drop,
        };
        let pump = cx.spawn(async move |this, cx| job.run(this, cx).await);
        // Store the pump on the view so a pane close drops it (ending the loop)
        // on top of dropping the session handle.
        if let Some(view) = self.agent_chat_view(pane_id).cloned() {
            view.update(cx, |v, _| v.attach_event_pump(pump));
        }
    }

    /// A live pane losing its stream is a connection failure, not necessarily
    /// a task failure: an idle pane may share a cwd with another active task.
    pub(in crate::workspace) fn agent_chat_stream_ended(
        &mut self,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.agent_chat_view(pane_id).cloned() else {
            return;
        };
        self.release_cli_resume(pane_id);
        let needs_disconnect_error = view.read(cx).needs_disconnect_error();
        let failed_to_start_prompt = {
            let view = view.read(cx);
            matches!(
                view.status(),
                AgentSessionStatus::PreparingRuntime(_)
                    | AgentSessionStatus::Connecting
                    | AgentSessionStatus::Handshaking(_)
            ) && view.queue().has_pending()
        };
        view.update(cx, |v, cx| v.abort_restore(cx));
        if !needs_disconnect_error {
            return;
        }
        let (syntax_theme, is_light) = self.agent_chat_theme_params(cx);
        let effect = view.update(cx, |v, cx| {
            v.apply_event(
                daruda_acp::AcpEvent::Error(daruda_acp::AcpFailure::TransportClosed {
                    message: s::agent_chat::error_stream_ended(),
                }),
                &syntax_theme,
                is_light,
                cx,
            )
        });
        self.relay_phone_ack_effect(pane_id, effect, cx);
        let settled = self.settle_agent_chat_activity(pane_id, &view, cx);
        // Startup can fail before a task's buffered prompt starts a turn;
        // there is no activity completion edge in that case.
        if !settled
            && failed_to_start_prompt
            && let Some(exec) =
                crate::runs::RunsHost::pane_execution(self.run_pane(pane_id), cx).cloned()
        {
            crate::runs::RunsHost::delivery_failed(
                exec,
                crate::runs::DeliveryFailure::Dropped(
                    daruda_store::tasks::machine::UndeliveredReason::ConnectFailed,
                ),
                cx,
            );
        }
        self.notify_status_docks(cx);
    }
}

// DIAG: an ACP adapter spawn that fails with `os error 2` means the
// launcher (`docker` / `npx` / `ssh`) was not on this process's PATH —
// a GUI launch whose `hydrate_path_from_login_shell` was skipped or
// bailed leaves only the minimal launchd PATH. Log the launcher +
// effective PATH once per connect so the failure has ground truth
// instead of a bare `-32603`. Info severity: no toast, NDJSON only.
//
// `command_diagnostic` rather than the command itself: an agent's
// declared environment is folded into that string as `KEY='value'`,
// and those values are whatever the user typed into Settings.
fn log_launch_command(launch_spec: &daruda_acp::LaunchSpec) {
    let path = std::env::var("PATH").unwrap_or_else(|_| "<unset>".to_string());
    let report = ErrorReport::new("ACP connect: resolved launch command")
        .severity(ErrorSeverity::Info)
        .with_context(
            "launcher",
            daruda_acp::command_diagnostic(&launch_spec.command),
        )
        .with_context("PATH", path)
        .at(file!(), line!())
        .dedup("agent_chat.connect.command")
        .build();
    daruda_store::observability::log_writer::LogWriter::log(report);
}

/// Runtime provisioning can download Node.js on the first run of a machine
/// without a usable system install. Milestones arrive on `progress_rx` and
/// drive a "preparing runtime…" banner, so a slow first-run download doesn't
/// look like a hang. The drain ends when the connect drops the sender.
fn spawn_runtime_progress_drain(
    pane_id: PaneId,
    mut progress_rx: UnboundedReceiver<NodeProgress>,
    cancellation: PreparationCancellation,
    cx: &mut Context<Workspace>,
) {
    cx.spawn(async move |this, cx| {
        while let Some(progress) = progress_rx.next().await {
            if cancellation.is_canceled() {
                break;
            }
            let Some(phase) = runtime_prep_phase(progress) else {
                continue;
            };
            let cont = this.update(cx, |ws, cx| {
                let Some(view) = ws.agent_chat_view(pane_id).cloned() else {
                    return false;
                };
                view.update(cx, |v, cx| {
                    // Only advance the banner while still in a connecting
                    // phase — never clobber a Connected/Error terminal state
                    // (the connect and drain tasks race to completion).
                    if matches!(
                        v.status(),
                        AgentSessionStatus::Connecting | AgentSessionStatus::PreparingRuntime(_)
                    ) {
                        v.set_preparing(phase, cx);
                    }
                });
                true
            });
            if !matches!(cont, Ok(true)) {
                break;
            }
        }
    })
    .detach();
}
