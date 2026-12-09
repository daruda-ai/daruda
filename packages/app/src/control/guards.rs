//! Three refusals that keep an autonomous agent from running away.
//!
//! The approval gate does most of the work — a creation loop cannot spin
//! without a human tapping each time — so these cover what a gate cannot: a
//! prompt loop with no creation in it, an unbounded queue, and a budget for
//! the case where the gate is approved as fast as it appears.
//!
//! App-level, not per-window, because that is where a tool call enters and
//! because two of the three are app-level facts: which pane the orchestrator
//! is (one per process) and how many worktrees the agent has made (its
//! budget, not a window's — the tools name a project, so a per-window counter
//! would grant the budget once per window).
//!
//! The limits are constants rather than settings on purpose. They bound
//! automation the user is not watching, and a lane agent with file tools
//! could raise a number in `config.toml` — so there is nothing to raise.
//!
//! **Two of the three are applied by the caller, not inherited.**
//! [`guard_agent_budget`] sits inside `exec::run_gated`, so every adapter gets
//! it; [`guard_self_target`] and [`guard_queue_depth`] are applied by
//! `super::mcp::dispatch`'s prompt guard, i.e. on the MCP path only. That
//! is deliberate — Telegram's `/say` is a person, and refusing them for
//! "addressing the orchestrator" would refuse the whole point of the app — but
//! a new adapter driving an *agent* has to apply those two itself.

use gpui::{App, Global};
use std::{cell::Cell, rc::Rc};

use crate::control::result::ControlError;
use crate::remote_channel::bridge::PaneRef;
use crate::window_registry::WindowRegistry;

pub(crate) use daruda_chat::QUEUE_DEPTH_MAX;

/// Worktrees the agent may create in one run of the app. Counts *only*
/// agent-created ones — a user with twenty lanes open must not find the
/// orchestrator unable to work.
pub(crate) const AGENT_LANE_BUDGET: u32 = 16;

/// How much of its budget the agent has spent.
///
/// Runtime only. A restart resetting it is the intent: the budget exists to
/// bound one unattended stretch, and the user relaunching the app is the
/// attention it was guarding against the absence of.
#[derive(Default)]
struct AgentBudget {
    created_lanes: u32,
    in_flight: Rc<Cell<u32>>,
}

/// A slot stays unavailable across asynchronous creation, returning on failure
/// or cancellation even when the dispatch future is dropped.
pub(super) struct CreationPermit {
    in_flight: Rc<Cell<u32>>,
}

impl CreationPermit {
    pub(super) fn finish(self, created: bool, cx: &mut App) {
        if created {
            note_agent_created_lane(cx);
        }
    }
}

impl Drop for CreationPermit {
    fn drop(&mut self) {
        self.in_flight.set(self.in_flight.get() - 1);
    }
}

pub(super) fn reserve_agent_lane(cx: &mut App) -> Result<CreationPermit, ControlError> {
    guard_agent_budget(cx)?;
    let in_flight = cx.default_global::<AgentBudget>().in_flight.clone();
    in_flight.set(in_flight.get() + 1);
    Ok(CreationPermit { in_flight })
}

impl Global for AgentBudget {}

/// A prompt from the orchestrator to itself makes a turn that makes a turn.
/// With lane agents holding no tools, this is the only pure software loop
/// left.
///
/// `protected` is the caller's to supply. Which pane the orchestrator owns is
/// the orchestrator's fact, and this module sits below it.
pub(crate) fn guard_self_target(
    target: PaneRef,
    protected: Option<PaneRef>,
) -> Result<(), ControlError> {
    if protected == Some(target) {
        return Err(ControlError::SelfTargetRefused);
    }
    Ok(())
}

/// Refuse a prompt for a pane that is already holding its limit.
///
/// A pre-check, not the enforcement: `AgentChatView::enqueue_prompt` caps the
/// queue itself, so a phone `/say` and in-app typing get the same bound. This
/// exists so a tool call is told *why* instead of watching its prompt vanish.
pub(crate) fn guard_queue_depth(target: PaneRef, cx: &mut App) -> Result<(), ControlError> {
    let mut depth = None;
    WindowRegistry::for_each_workspace(cx, |ws, _window, cx| {
        if ws.uuid() == target.workspace {
            depth = ws.agent_chat_queue_depth(target.pane.into(), cx);
        }
    });
    match depth {
        // A pane that is not there is the caller's other error, not this one.
        None => Ok(()),
        Some(depth) if depth >= QUEUE_DEPTH_MAX => Err(ControlError::QueueFull),
        Some(_) => Ok(()),
    }
}

/// Refuse a creation the agent has no budget left for. Checked before the
/// approval card, since there is nothing to ask the user about.
pub(crate) fn guard_agent_budget(cx: &mut App) -> Result<(), ControlError> {
    let budget = cx.default_global::<AgentBudget>();
    if budget.created_lanes + budget.in_flight.get() >= AGENT_LANE_BUDGET {
        return Err(ControlError::AgentLimitReached);
    }
    Ok(())
}

/// Spend one worktree of the budget, for a creation that left one: a success
/// or a refusal naming the worktree it kept (see `exec::gated`).
pub(crate) fn note_agent_created_lane(cx: &mut App) {
    let budget = cx.default_global::<AgentBudget>();
    budget.created_lanes = budget.created_lanes.saturating_add(1);
}

#[cfg(test)]
pub(crate) fn spent_budget_for_test(cx: &App) -> u32 {
    cx.try_global::<AgentBudget>()
        .map_or(0, |b| b.created_lanes)
}

#[cfg(test)]
mod tests;
