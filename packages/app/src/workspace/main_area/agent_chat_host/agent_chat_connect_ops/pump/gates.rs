//! Refusals checked before a connect is planned. Each parks the pane in
//! `Error` and returns `true` when the connect must not proceed.

use crate::surface::strings as s;
use crate::workspace::Workspace;
use crate::workspace::main_area::pane_tree::PaneId;
use gpui::Context;

impl Workspace {
    /// A restored CLI session another pane already mirrors live cannot be
    /// resumed here too.
    pub(super) fn refuse_claimed_cli_resume(
        &mut self,
        pane_id: PaneId,
        resume: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(session) = resume
            && self
                .agent_chat_view(pane_id)
                .is_some_and(|view| !view.read(cx).is_read_only())
            && !self.claim_restored_cli_chat(pane_id, session, cx)
        {
            if let Some(view) = self.agent_chat_view(pane_id).cloned() {
                view.update(cx, |view, cx| {
                    view.set_error(s::task::cli_session_in_use(), daruda_acp::Remedy::Retry, cx)
                });
            }
            return true;
        }
        false
    }

    /// Stands in for the whole connect while tests install
    /// `TestAgentConnections`: attach a detached handle and fold `Connected`.
    #[cfg(test)]
    pub(super) fn connect_test_double(&mut self, pane_id: PaneId, cx: &mut Context<Self>) -> bool {
        let Some((probes, requested)) = cx
            .try_global::<super::super::TestAgentConnections>()
            .map(|connections| (connections.probes.clone(), connections.requested.clone()))
        else {
            return false;
        };
        if let Some(preferences) = self.connect_session_preferences(pane_id, cx) {
            requested.borrow_mut().push((pane_id, preferences));
        }
        if let Some(view) = self.agent_chat_view(pane_id).cloned() {
            let (handle, probe) = daruda_acp::AcpSessionHandle::detached_for_test();
            probes.borrow_mut().push(probe);
            view.update(cx, |view, _| view.attach_handle(handle));
            self.fold_agent_chat_event(
                pane_id,
                daruda_acp::AcpEvent::Connected {
                    session_id: format!("test-session-{pane_id}"),
                    modes: None,
                    config_options: Vec::new(),
                    capabilities: Default::default(),
                    login_methods: Vec::new(),
                    program: None,
                },
                cx,
            );
        }
        true
    }

    /// A CLI snapshot mirrors one exact session; with nothing to load there
    /// is nothing to show, and `session/new` would invent a conversation.
    pub(super) fn refuse_sessionless_connect(
        &mut self,
        pane_id: PaneId,
        read_only: bool,
        exact_flow: bool,
        has_resume: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if has_resume || !(read_only || exact_flow) {
            return false;
        }
        if let Some(view) = self.agent_chat_view(pane_id).cloned() {
            view.update(cx, |v, cx| {
                v.set_error(
                    if exact_flow {
                        s::flow::session_legacy()
                    } else {
                        s::task::cli_read_only()
                    },
                    daruda_acp::Remedy::NoneAvailable,
                    cx,
                )
            });
        }
        true
    }

    /// A task's chat (an exact restore or a pane bound to a run) must not
    /// start under an agent or account that no longer exists.
    pub(super) fn refuse_missing_task_identity(
        &mut self,
        pane_id: PaneId,
        strict_restore: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if (strict_restore
            || crate::runs::RunsHost::pane_execution(self.run_pane(pane_id), cx).is_some())
            && let Some(view) = self.agent_chat_view(pane_id).cloned()
        {
            let chat = view.read(cx);
            let account = self
                .main_area
                .pane(pane_id)
                .and_then(|pane| pane.agent_chat_content())
                .and_then(|chat| chat.account.to_persisted());
            if !self.task_chat_identity_available(chat.agent_id(), account) {
                view.update(cx, |v, cx| {
                    v.set_error(
                        s::task::chat_missing_agent(),
                        daruda_acp::Remedy::Configure,
                        cx,
                    )
                });
                self.notify_status_docks(cx);
                self.fail_agent_chat_start(
                    pane_id,
                    daruda_store::tasks::machine::StartFailure::AgentMissing,
                    cx,
                );
                return true;
            }
        }
        false
    }
}
