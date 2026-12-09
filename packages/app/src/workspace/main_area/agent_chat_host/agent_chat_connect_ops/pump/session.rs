//! The background half of a connect: account preparation, the adapter
//! connect, and the event pump that runs until the stream ends.

use super::super::{
    AgentChatConnectionPlan, fail_connect_account_prepare, retries_fresh, session_resume,
};
use crate::agent::account::PreparedAccount;
use crate::workspace::Workspace;
use crate::workspace::main_area::agent_chat_host::agent_chat_event_ops::PumpStep;
use crate::workspace::main_area::pane_tree::PaneId;
use daruda_acp::preparation::{CancelPreparationOnDrop, PreparationCancellation};
use daruda_acp::{
    AcpClientError, AcpEvent, AcpSessionHandle, ClientCapabilitiesView, NodeProgress,
    connect_prepared_session_with_capabilities,
};
use daruda_chat::view::AgentSessionStatus;
use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::project::PaneCwd;
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use gpui::{AsyncApp, WeakEntity};

type Connected = (AcpSessionHandle, UnboundedReceiver<AcpEvent>);

/// Everything the pump task moves in from the foreground connect.
pub(super) struct ConnectJob {
    pub(super) pane_id: PaneId,
    pub(super) plan: AgentChatConnectionPlan,
    pub(super) resume: Option<String>,
    pub(super) strict_restore: bool,
    /// Kept for a fresh-session fallback if a resume fails.
    pub(super) retry_cwd: PaneCwd,
    pub(super) progress_tx: UnboundedSender<NodeProgress>,
    pub(super) cancellation: PreparationCancellation,
    pub(super) cancel_on_drop: CancelPreparationOnDrop,
}

/// What the event pump needs to retry a failed best-effort resume fresh.
struct FreshRetry {
    was_resume: bool,
    strict_restore: bool,
    cwd: PaneCwd,
}

/// The adapter connect itself, run on the background executor.
struct AdapterConnect {
    agent_id: String,
    launch_spec: daruda_acp::LaunchSpec,
    connect_cwd: std::path::PathBuf,
    initial_model: Option<String>,
    initial_modes: Vec<String>,
    mcp_servers: Vec<daruda_acp::McpServer>,
    resume: Option<String>,
    strict_restore: bool,
    progress_tx: UnboundedSender<NodeProgress>,
    cancellation: PreparationCancellation,
}

impl ConnectJob {
    pub(super) async fn run(self, this: WeakEntity<Workspace>, cx: &mut AsyncApp) {
        let ConnectJob {
            pane_id,
            plan,
            resume,
            strict_restore,
            retry_cwd,
            progress_tx,
            cancellation,
            cancel_on_drop,
        } = self;
        let _cancel_preparation = cancel_on_drop;
        let AgentChatConnectionPlan {
            agent_id,
            launch_spec,
            connect_cwd,
            initial_model,
            initial_modes,
            prepared,
            mcp_servers,
        } = plan;
        // A failure aborts the connect: the user picked this account, and
        // silently continuing would run the session as a different one.
        if let Some(account) = prepared
            && let Err(detail) = prepare_account_dir(account, cx).await
        {
            fail_connect_account_prepare(&this, pane_id, detail, cx);
            return;
        }
        let retry = FreshRetry {
            was_resume: resume.is_some(),
            strict_restore,
            cwd: retry_cwd,
        };
        let connect = AdapterConnect {
            agent_id,
            launch_spec,
            connect_cwd,
            initial_model,
            initial_modes,
            mcp_servers,
            resume,
            strict_restore,
            progress_tx,
            cancellation,
        };
        // `connect` is synchronous (it provisions node, parses the command,
        // and spawns the connection task); run it on the background executor
        // so the download / smol `spawn` bind to a worker thread rather than
        // the main loop.
        let connected = cx
            .background_executor()
            .spawn(async move { connect.connect() })
            .await;

        match connected {
            Ok((handle, events)) => {
                if !attach_connected_handle(&this, pane_id, handle, cx) {
                    return;
                }
                pump_events(&this, pane_id, events, retry, cx).await;
            }
            Err(err) => fail_connect(&this, pane_id, err, cx),
        }
    }
}

impl AdapterConnect {
    /// The progress sender is dropped when this returns, ending the
    /// foreground runtime-progress drain.
    fn connect(self) -> Result<Connected, AcpClientError> {
        let AdapterConnect {
            agent_id,
            launch_spec,
            connect_cwd,
            initial_model,
            initial_modes,
            mcp_servers,
            resume,
            strict_restore,
            progress_tx,
            cancellation,
        } = self;
        let mut progress = move |milestone| drop(progress_tx.unbounded_send(milestone));
        // Refuses under test, so no real adapter ever signs in.
        let adapter =
            crate::agent::adapter_prep::prepare(&launch_spec, &cancellation, &mut progress)?;
        // `Some` resumes the persisted session (`session/load`);
        // `None` starts a fresh session (`session/new`).
        connect_prepared_session_with_capabilities(
            adapter,
            daruda_acp::SessionRequest {
                cwd: connect_cwd,
                initial_model,
                initial_modes,
                resume: session_resume(resume, strict_restore),
                mcp_servers,
            },
            &agent_id,
            ClientCapabilitiesView {
                notices: true,
                compaction: true,
                questions: true,
            },
        )
    }
}

/// Prep the managed account's config dir before anything spawns (Claude
/// mirrors shared MCP servers into it; Codex materializes its home). The
/// canonical sources can be multi-megabyte, so this stays on the background
/// executor.
async fn prepare_account_dir(account: PreparedAccount, cx: &mut AsyncApp) -> Result<(), String> {
    cx.background_executor()
        .spawn(async move {
            daruda_agent::accounts::recipe_for(account.recipe)
                .prepare_dir(&account.config_dir)
                .map_err(|e| e.to_string())
        })
        .await
}

/// Store the handle on the view and clear any lingering "preparing runtime"
/// banner — the adapter is now spawning (handshake in flight), so the state
/// is plain Connecting until the event pump reports it live. Returns `false`
/// when the view/window is already gone; the handle drops, closing the
/// session.
fn attach_connected_handle(
    this: &WeakEntity<Workspace>,
    pane_id: PaneId,
    handle: AcpSessionHandle,
    cx: &mut AsyncApp,
) -> bool {
    let stored = this.update(cx, |ws, cx| {
        let Some(view) = ws.agent_chat_view(pane_id).cloned() else {
            return false;
        };
        view.update(cx, |v, cx| {
            v.attach_handle(handle);
            if matches!(v.status(), AgentSessionStatus::PreparingRuntime(_)) {
                v.set_connecting(cx);
            }
        });
        true
    });
    matches!(stored, Ok(true))
}

/// Pump the event stream until end-of-stream (handle dropped on pane close,
/// or terminal protocol error). Each event is folded through the view, which
/// notifies itself.
async fn pump_events(
    this: &WeakEntity<Workspace>,
    pane_id: PaneId,
    mut events: UnboundedReceiver<AcpEvent>,
    retry: FreshRetry,
    cx: &mut AsyncApp,
) {
    let mut connected_seen = false;
    while let Some(event) = events.next().await {
        // A rejected `session/load` (stale / expired / unknown persisted id)
        // surfaces as `AcpEvent::Error` on the stream — `run_connection` runs
        // detached, so the sync connect `Err` never sees it. Before any
        // `Connected`, treat a resume's error as a failed load and retry once
        // as a fresh session. Bounded: the retry runs with `resume = None`, so
        // its own error can't loop back here.
        if retries_fresh(
            retry.was_resume,
            retry.strict_restore,
            connected_seen,
            &event,
        ) && let AcpEvent::Error(failure) = &event
        {
            let detail = failure.message().to_owned();
            retry_fresh_after_failed_load(this, pane_id, detail, &retry.cwd, cx);
            return;
        }
        if matches!(&event, AcpEvent::Connected { .. }) {
            connected_seen = true;
        }
        let step = this.update(cx, |ws, cx| ws.fold_agent_chat_event(pane_id, event, cx));
        match step {
            Ok(PumpStep::Continue) => {}
            // The pane already let go of its session; the stream
            // ending now is not a failure to report.
            Ok(PumpStep::Release) => return,
            // Workspace/window gone (Err) or view gone — stop pumping.
            Ok(PumpStep::Stop) | Err(_) => break,
        }
    }
    // EOF without a terminal event can occur before connect or
    // while idle. Release replay and retire any still-live pane
    // through the same failure path as a pending-request EOF.
    // SILENT-OK: view/window already gone at end-of-stream — nothing to release
    let _ = this.update(cx, |ws, cx| {
        ws.agent_chat_stream_ended(pane_id, cx);
    });
}

/// Return the pane to a plain connecting state and start a fresh
/// `session/new` connect, whose pump supersedes the current one. The stale
/// id stays persisted until the fresh session's `Connected` overwrites it.
fn retry_fresh_after_failed_load(
    this: &WeakEntity<Workspace>,
    pane_id: PaneId,
    detail: String,
    cwd: &PaneCwd,
    cx: &mut AsyncApp,
) {
    // SILENT-OK: workspace/window dropped before the resume retry could start
    let _ = this.update(cx, |ws, cx| {
        if let Some(view) = ws.agent_chat_view(pane_id).cloned() {
            view.update(cx, |v, cx| {
                // Release the replay gate and return to a plain connecting
                // state before the retry. Drop the stale handle too: until the
                // fresh connect reaches `Connected`, user prompts must remain
                // queued client-side rather than entering the failed load's
                // closed command channel.
                v.detach_handle();
                v.begin_connect(None, cx);
            });
        }
        let report = ErrorReport::new("ACP session/load resume failed; retrying fresh")
            .severity(ErrorSeverity::Warning)
            .with_context("detail", detail)
            .at(file!(), line!())
            .dedup("agent_chat.resume_fallback")
            .build();
        daruda_store::observability::log_writer::LogWriter::log(report);
        ws.connect_agent_chat(pane_id, cwd.clone(), None, cx);
    });
}

/// No ACP request ran: a preparation failure is not evidence of an invalid
/// saved session, so its resume target stays intact.
fn fail_connect(
    this: &WeakEntity<Workspace>,
    pane_id: PaneId,
    err: AcpClientError,
    cx: &mut AsyncApp,
) {
    let failure = err.into_failure();
    let detail = failure.message().to_owned();
    // SILENT-OK: workspace/window dropped before connect resolved
    let _ = this.update(cx, |ws, cx| {
        ws.fail_agent_chat_task(pane_id, cx);
        if let Some(view) = ws.agent_chat_view(pane_id).cloned() {
            let (syntax_theme, is_light) = ws.agent_chat_theme_params(cx);
            let effect = view.update(cx, |v, cx| {
                v.apply_event(AcpEvent::Error(failure), &syntax_theme, is_light, cx)
            });
            ws.relay_phone_ack_effect(pane_id, effect, cx);
            // Connecting → Error clears the badge (maps to `None`); dirty the
            // cached docks so the stale Connecting badge doesn't linger after
            // the pulse stops.
            ws.notify_status_docks(cx);
        }
        let report = ErrorReport::new(crate::surface::strings::error::acp_connect_failed())
            .severity(ErrorSeverity::Error)
            .with_context("detail", detail)
            .at(file!(), line!())
            .dedup("agent_chat.connect")
            .build();
        ws.report_error(report, cx);
    });
}
