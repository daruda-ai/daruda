//! Putting an agent's permission request to a person, and recording the
//! answer on the run log.

use crate::NodeId;
use std::time::Duration;

/// Who is asking. A repair's fix session is not a node, so it asks as the
/// gate whose repair it is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskOwner {
    Node {
        node: NodeId,
        generation: u32,
        attempt: u32,
    },
    Fix {
        gate: NodeId,
    },
}

impl AskOwner {
    /// The node a host shows the question against: the asking node, or the
    /// gate whose fix is asking.
    pub fn node(&self) -> &NodeId {
        match self {
            AskOwner::Node { node, .. } => node,
            AskOwner::Fix { gate } => gate,
        }
    }
}

/// One permission request handed to a person, with the way back.
///
/// The reply channel travels inside the request rather than being matched
/// up by id afterwards, so answering a question that is no longer live fails
/// instead of landing elsewhere. Bounded to one: the first answer wins.
#[derive(Debug, Clone)]
pub struct PendingAsk {
    pub owner: AskOwner,
    /// The id the run log gave this question. Unique within the run, across
    /// resumes too.
    pub ask_id: u64,
    pub request: AskRequest,
    pub reply: smol::channel::Sender<daruda_acp::PermissionDecision>,
}

/// The engine closed the question before this answer arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the run is no longer waiting for this answer")]
pub struct AskClosed;

impl PendingAsk {
    /// Answer the question. `Err` when the engine has already abandoned it.
    pub fn answer(&self, decision: daruda_acp::PermissionDecision) -> Result<(), AskClosed> {
        self.reply.try_send(decision).map_err(|_| AskClosed)
    }
}

/// What a person said to one question. Coarser than the decision that went
/// on the wire: which option they picked is the transcript's to keep, and
/// what a *record* has to answer is whether the work was allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskAnswer {
    Allowed,
    Refused,
    /// Nobody answered — the host went away, or the run was stopped while
    /// the question was still up.
    Unanswered,
}

/// What one runner call spent waiting for a person, and what they said.
///
/// One value because the two are only meaningful together: a record that
/// says an attempt waited forty minutes without saying what came of it
/// leaves the reader to open the transcript, and the answer is often the
/// reason the attempt ended the way it did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Waiting {
    pub total: Duration,
    pub answers: Vec<AskAnswer>,
}

impl Waiting {
    /// Whether anybody refused. The one thing a failure line needs from
    /// this: a node that wrote nothing after a refusal did not simply fail
    /// to write.
    pub fn any_refused(&self) -> bool {
        self.answers.contains(&AskAnswer::Refused)
    }
}

/// The question itself, in host terms. Built from the protocol request by
/// the runner, through `daruda_acp`'s own conversion, so no protocol type
/// crosses this boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct AskRequest {
    pub tool: String,
    /// What the tool is about to do, when the adapter said. A tool name
    /// alone ("Bash") is not a question a person can answer.
    pub detail: Option<String>,
    pub options: Vec<daruda_acp::PermissionChoice>,
}

/// The host's answering port, narrowed to the one thing a runner may do
/// with it. Every question is committed to the run log before the host sees
/// it, and closed there however the wait ends.
pub struct AskChannel {
    tx: smol::channel::Sender<PendingAsk>,
    log: crate::run_log::store::FlowRunStore,
}

impl AskChannel {
    pub(crate) fn new(
        tx: smol::channel::Sender<PendingAsk>,
        log: crate::run_log::store::FlowRunStore,
    ) -> Self {
        Self { tx, log }
    }

    /// Put the question to the host and wait for the answer. A question the
    /// log could not record, or a host that is gone, is no answer.
    pub(crate) async fn ask(
        &self,
        owner: &AskOwner,
        request: AskRequest,
    ) -> daruda_acp::PermissionDecision {
        use crate::run_log::machine::{AbandonReason, FlowRunEvent};
        let cancelled = daruda_acp::PermissionDecision::Cancelled;
        let raised = self
            .log
            .commit(FlowRunEvent::ask_raised(owner.clone(), (&request).into()))
            .await;
        let Ok(committed) = raised else {
            return cancelled;
        };
        let FlowRunEvent::AskRaised { id, .. } = committed.event else {
            return cancelled;
        };
        let mut open = OpenQuestion {
            log: &self.log,
            id: Some(id),
        };
        let (reply, answers) = smol::channel::bounded(1);
        let sent = self.tx.try_send(PendingAsk {
            owner: owner.clone(),
            ask_id: id,
            request,
            reply,
        });
        if sent.is_err() {
            open.close(AbandonReason::HostGone).await;
            return cancelled;
        }
        match answers.recv().await {
            Ok(decision) => {
                open.answered(&decision).await;
                decision
            }
            Err(_) => {
                open.close(AbandonReason::HostGone).await;
                cancelled
            }
        }
    }
}

/// A question the log holds open. Dropped unanswered — the asking call was
/// stopped or timed out — it closes itself, so no open question outlives
/// the wait for it.
struct OpenQuestion<'a> {
    log: &'a crate::run_log::store::FlowRunStore,
    id: Option<u64>,
}

impl OpenQuestion<'_> {
    async fn answered(&mut self, decision: &daruda_acp::PermissionDecision) {
        if let Some(id) = self.id.take() {
            let answer = decision.into();
            let event = crate::run_log::machine::FlowRunEvent::AskAnswered { id, answer };
            // SILENT-OK: a failed commit closes the log; the attempt's own
            // settle reports it.
            let _ = self.log.commit(event).await;
        }
    }

    async fn close(&mut self, reason: crate::run_log::machine::AbandonReason) {
        if let Some(id) = self.id.take() {
            let event = crate::run_log::machine::FlowRunEvent::AskAbandoned { id, reason };
            // SILENT-OK: as in `answered`.
            let _ = self.log.commit(event).await;
        }
    }
}

impl Drop for OpenQuestion<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.log
                .commit_detached(crate::run_log::machine::FlowRunEvent::AskAbandoned {
                    id,
                    reason: crate::run_log::machine::AbandonReason::Interrupted,
                });
        }
    }
}

/// One asker's way to the host: the run's channel and who is asking.
pub struct AskPort<'a> {
    channel: &'a AskChannel,
    owner: AskOwner,
}

impl<'a> AskPort<'a> {
    pub(crate) fn new(channel: &'a AskChannel, owner: AskOwner) -> Self {
        Self { channel, owner }
    }

    pub(crate) async fn ask(&self, request: AskRequest) -> daruda_acp::PermissionDecision {
        self.channel.ask(&self.owner, request).await
    }
}

/// What this node does when the agent asks for permission.
///
/// `Ask` carries the port rather than sitting beside an `Option` of it:
/// a policy of "ask a person" with nobody to ask is not a state worth
/// representing, and [`crate::request::validate_request`] is the one place
/// that has to rule it out.
pub enum Permission<'a> {
    Deny,
    AllowOnce,
    Ask(AskPort<'a>),
}

impl Permission<'_> {
    /// Whether a request arriving at all means the node was launched in
    /// the wrong mode. Only `Deny` says that — a person declining one tool
    /// is a judgement, not a misconfiguration.
    pub(crate) fn denies(&self) -> bool {
        matches!(self, Permission::Deny)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_shows_its_question_against_the_asking_node_or_the_fixed_gate() {
        for (label, owner, expected) in [
            (
                "a node asks as itself",
                AskOwner::Node {
                    node: NodeId::from("build"),
                    generation: 2,
                    attempt: 3,
                },
                "build",
            ),
            (
                "a fix session asks as its gate",
                AskOwner::Fix {
                    gate: NodeId::from("gate"),
                },
                "gate",
            ),
        ] {
            assert_eq!(owner.node(), &NodeId::from(expected), "{label}");
        }
    }

    #[test]
    fn only_a_refusal_counts_as_refused() {
        for (label, answers, expected) in [
            ("nobody asked", vec![], false),
            (
                "allowed and unanswered",
                vec![AskAnswer::Allowed, AskAnswer::Unanswered],
                false,
            ),
            (
                "one refusal among allows",
                vec![AskAnswer::Allowed, AskAnswer::Refused],
                true,
            ),
        ] {
            let waiting = Waiting {
                total: Duration::ZERO,
                answers,
            };
            assert_eq!(waiting.any_refused(), expected, "{label}");
        }
    }

    fn pending() -> (
        PendingAsk,
        smol::channel::Receiver<daruda_acp::PermissionDecision>,
    ) {
        let (reply, answers) = smol::channel::bounded(1);
        let ask = PendingAsk {
            owner: AskOwner::Fix {
                gate: NodeId::from("gate"),
            },
            ask_id: 1,
            request: AskRequest {
                tool: "Bash".to_string(),
                detail: None,
                options: Vec::new(),
            },
            reply,
        };
        (ask, answers)
    }

    /// The reply channel holds one answer: a second one, or one sent after
    /// the engine stopped waiting, is refused rather than queued.
    #[test]
    fn the_first_answer_wins_and_a_closed_question_refuses_more() {
        let (ask, answers) = pending();
        assert_eq!(
            ask.answer(daruda_acp::PermissionDecision::Cancelled),
            Ok(())
        );
        assert_eq!(
            ask.answer(daruda_acp::PermissionDecision::Cancelled),
            Err(AskClosed),
            "a second answer must not land"
        );

        let (ask, answers_dropped) = pending();
        drop(answers_dropped);
        assert_eq!(
            ask.answer(daruda_acp::PermissionDecision::Cancelled),
            Err(AskClosed),
            "an abandoned question takes no answer"
        );
        drop(answers);
    }
}
