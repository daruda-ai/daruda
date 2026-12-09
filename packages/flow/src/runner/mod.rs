//! What it means to run one node, without saying how. The scheduler drives
//! this trait; the real ACP and process runners implement it later, and the
//! tests implement it with a script.

pub mod acp;
mod ask;
mod cancel;
mod context;
mod failure;
pub mod process;
mod result;

pub use acp::{AcpRunner, OverageStop};
pub use ask::{
    AskAnswer, AskChannel, AskClosed, AskOwner, AskPort, AskRequest, PendingAsk, Permission,
    Waiting,
};
pub(crate) use cancel::{CANCELED, canceled, sleep};
pub use cancel::{CancelToken, StopKind};
pub use context::{RunContext, SpawnedGroup};
pub use failure::{BreachKind, ContractBreach, NodeFailure, OutputContract};
pub use process::ProcessRunner;
pub use result::{RunResult, ToolOutcome, ToolUse};

use crate::model::AgentSpec;

/// One attempt at one node. Async because a real runner has to race the
/// event stream against a timer and cancel on expiry — that responsibility
/// belongs to the implementor, not to the scheduler.
pub trait NodeRunner {
    /// Optional setup owned by the concrete runner, reused by all of its nodes.
    fn prepare_agent(&self, _id: &str, _cancel: &CancelToken) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn run_agent<'a>(
        &'a self,
        ctx: &'a RunContext<'a>,
        agent: &'a AgentSpec,
        prompt: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = RunResult> + 'a>>;

    fn run_command<'a>(
        &'a self,
        ctx: &'a RunContext<'a>,
        run: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = RunResult> + 'a>>;
}

/// The pair a real run needs: an agent node opens a session, a command node
/// starts a shell. Each of the two refuses the other kind by name, so a host
/// that passed one alone would fail half its nodes.
///
/// The dispatch lives here rather than in every host because the scheduler
/// already picks the method by node kind — this only says which runner owns
/// which method, which is the crate's own knowledge.
pub struct Runners {
    pub agent: AcpRunner,
    pub command: ProcessRunner,
}

impl NodeRunner for Runners {
    fn prepare_agent(&self, id: &str, cancel: &CancelToken) -> Result<Vec<String>, String> {
        self.agent.prepare_agent(id, cancel)
    }

    fn run_agent<'a>(
        &'a self,
        ctx: &'a RunContext<'a>,
        agent: &'a AgentSpec,
        prompt: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = RunResult> + 'a>> {
        self.agent.run_agent(ctx, agent, prompt)
    }

    fn run_command<'a>(
        &'a self,
        ctx: &'a RunContext<'a>,
        run: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = RunResult> + 'a>> {
        self.command.run_command(ctx, run)
    }
}
