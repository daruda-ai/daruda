//! `impl Workspace` for the external control surface.
//!
//! Two shapes only: a read-only snapshot the app-level dispatcher aggregates
//! across windows, and targeted actions that delegate to the existing agent
//! chat ops. Nothing here is a new mutation site — every write goes through a
//! method that already owned it.

use gpui::{App, Context};

use crate::control::exec::CommandOrigin;
use crate::control::result::{
    Activity, ChatSummary, ControlError, Health, LaneEntry, LaneHandle, SendDisposition,
    StopDisposition,
};
use crate::remote_channel::bridge::PaneRef;
use crate::workspace::Workspace;
use crate::workspace::main_area::pane_tree::PaneId;
use crate::workspace::project_order::TopRow;
use daruda_chat::view::{ActivityState, AgentChatView, AgentSessionStatus, PromptDispatch};
use daruda_control_types::agent_text::{bound_agent_text, one_line, sanitize_title};
use daruda_store::project::{LaneRef, ProjectId};
use std::collections::HashMap;

mod arrangement;
mod disclosure;
mod slash;
#[cfg(test)]
mod test_hooks;

pub(crate) use arrangement::{ArrangedLane, ArrangedProject, ArrangedSection};
pub(crate) use disclosure::ChatDisclosure;
pub(crate) use slash::SlashClaim;

/// What a newly opened chat is called, for the two surfaces that have to name
/// it: the phone ping and the tool result.
pub(crate) struct ChatLabel {
    pub(crate) path: String,
    /// The agent the pane actually resolved to — not what the caller asked
    /// for. A request naming an id the catalog does not hold opens the
    /// default agent, and reporting the request back would hide that.
    pub(crate) agent: String,
    /// How phone text names the agent and the permission mode the pane asks
    /// for, bounded and set in isolates as a card names them: for a person
    /// only, never a tool result, which names the agent by `agent`.
    /// Requested, not applied: a chat is announced before its session
    /// connects.
    pub(crate) shown: ChatDisclosure,
}

impl Workspace {
    /// Every agent-chat pane in this window, paired with the lane it lives in.
    ///
    /// Read-only on purpose: the caller runs this inside
    /// `WindowRegistry::for_each_workspace`, which is already inside a
    /// `Workspace::update`. Mutating an entity there, or reading one twice,
    /// is the re-entrancy panic in AGENTS.md pitfall 5.
    pub(crate) fn control_snapshot(&self, cx: &App) -> Vec<(LaneRef, ChatSummary)> {
        let active = self.active;
        let uuid = self.uuid();
        self.lane_agent_chats()
            .filter_map(|(pane_id, view)| {
                let lane_ref = self.lane_ref_for_pane(pane_id)?;
                let unread = self.lane_for(lane_ref).is_some_and(|l| l.is_unread);
                let v = view.read(cx);
                Some((
                    lane_ref,
                    ChatSummary {
                        target: PaneRef {
                            workspace: uuid,
                            pane: pane_id.0,
                        },
                        agent: v.agent_id().to_owned(),
                        agent_name: v.agent_name().to_owned(),
                        is_active_lane: lane_ref == active,
                        activity: map_activity(v.activity_state()),
                        health: map_health(v.status()),
                        unread,
                        title: v.activity_title().and_then(sanitize_title),
                        last_activity: last_activity_unix(v),
                        tab_name: self.pane_tab_name(pane_id),
                    },
                ))
            })
            .collect()
    }

    /// This window's agent-chat panes arranged as the project sidebar shows
    /// their projects: groups and ungrouped projects in its order, a
    /// project's lanes in tab order, a lane's panes by id as `/list` has
    /// them. Lanes, projects and groups without a pane are left out, and a
    /// project the sidebar shows nowhere (one naming a missing group) too.
    ///
    /// Read-only, for the same reason as [`Self::control_snapshot`].
    pub(crate) fn control_arrangement(&self, cx: &App) -> Vec<ArrangedSection<ChatSummary>> {
        let mut by_lane: HashMap<LaneRef, Vec<ChatSummary>> = HashMap::new();
        for (lane, summary) in self.control_snapshot(cx) {
            by_lane.entry(lane).or_default().push(summary);
        }
        for panes in by_lane.values_mut() {
            panes.sort_by_key(|summary| summary.target.pane);
        }
        let mut project_at = |index: usize| {
            let project = &self.projects[index];
            let mut lanes: Vec<&crate::lane::Lane> = project.lanes.iter().collect();
            lanes.sort_by_key(|lane| lane.tab_order);
            let lanes: Vec<ArrangedLane<ChatSummary>> = lanes
                .into_iter()
                .filter_map(|lane| {
                    let panes = by_lane.remove(&LaneRef {
                        project: project.id,
                        lane: lane.id,
                    })?;
                    Some(ArrangedLane {
                        name: lane.display_name(),
                        panes,
                    })
                })
                .collect();
            (!lanes.is_empty()).then(|| ArrangedProject {
                name: project.name.clone(),
                lanes,
            })
        };
        let (groups, projects) = self.project_order_keys();
        crate::workspace::project_order::arrange(&groups, &projects)
            .into_iter()
            .filter_map(|row| match row {
                TopRow::Group { group, members } => {
                    let projects: Vec<_> =
                        members.into_iter().filter_map(&mut project_at).collect();
                    (!projects.is_empty()).then(|| ArrangedSection::Group {
                        name: self.groups.at(group).name.clone(),
                        projects,
                    })
                }
                TopRow::UngroupedProject(project) => {
                    project_at(project).map(ArrangedSection::Project)
                }
            })
            .collect()
    }

    /// This project's display name, or the empty string when the id no longer
    /// resolves — a listing row is grouped by name, so a missing project must
    /// not drop the row it owns.
    pub(crate) fn control_project_name(&self, id: ProjectId) -> String {
        self.project_for(id)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    /// This lane's display name. Same fallback reasoning as
    /// [`Self::control_project_name`].
    pub(crate) fn control_lane_name(&self, target: LaneRef) -> String {
        self.lane_for(target)
            .map(|l| l.display_name())
            .unwrap_or_default()
    }

    /// How a chat the control surface just opened is named: its worktree path,
    /// the agent id it actually resolved to, and that agent's display name.
    /// Both halves of the agent, because they answer different questions — the
    /// id is what a caller passes back, the name is what a person reads — and
    /// both are workspace-private, so this is the one way out. `None` when the
    /// pane is gone.
    pub(crate) fn control_chat_label(&self, pane: PaneId, cx: &App) -> Option<ChatLabel> {
        let lane = self.lane_ref_for_pane(pane)?;
        let view = self.agent_chat_view(pane)?.read(cx);
        let preferences = view.session_preferences(&self.mirrors.agents);
        // User-set names a phone announcement shows, flattened as a card's.
        Some(ChatLabel {
            path: crate::surface::strings::control::lane_path(
                one_line(&self.control_project_name(lane.project)),
                one_line(&self.control_lane_name(lane)),
            ),
            agent: view.agent_id().to_owned(),
            shown: self.chat_disclosure_of(view.agent_id(), view.agent_name(), preferences),
        })
    }

    /// This lane's position in its project's tab strip — the listing's sort
    /// key, so ordinals follow the order the left dock shows.
    pub(crate) fn control_lane_tab_order(&self, target: LaneRef) -> u32 {
        self.lane_for(target).map(|l| l.tab_order).unwrap_or(0)
    }

    /// Every worktree in this window, grouped by project and then in tab
    /// order within it.
    ///
    /// Deliberately not derived from [`Self::control_snapshot`]: that one is
    /// chat-scoped, so a worktree with no agent chat in it — which is exactly
    /// the one a caller wants to open a chat in — has no row there.
    pub(crate) fn control_lane_list(&self) -> Vec<LaneEntry> {
        let active = self.active;
        let uuid = self.uuid();
        let mut lanes: Vec<(u32, LaneEntry)> = self
            .projects
            .lanes()
            .map(|(target, project, lane)| {
                (
                    lane.tab_order,
                    LaneEntry {
                        target: LaneHandle::new(uuid, target),
                        project: project.name.clone(),
                        name: lane.display_name(),
                        is_active: target == active,
                        chats: self.control_chat_count(target),
                    },
                )
            })
            .collect();
        // Name first so the listing reads alphabetically, then id so two
        // projects sharing a basename stay apart instead of interleaving
        // their worktrees — the same key `control::exec::listing::collect_rows` sorts
        // its chat rows by, for the same reason.
        lanes.sort_by(|a, b| {
            a.1.project
                .cmp(&b.1.project)
                .then_with(|| a.1.target.project.cmp(&b.1.target.project))
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| a.1.target.lane.cmp(&b.1.target.lane))
        });
        lanes.into_iter().map(|(_, entry)| entry).collect()
    }

    /// How many agent-chat panes one worktree holds. A worktree that has never
    /// been activated has no runtime entry, which is zero rather than missing.
    fn control_chat_count(&self, target: LaneRef) -> u32 {
        self.main_area
            .runtimes
            .get(&target)
            .map_or(0, |rt| {
                rt.panes
                    .iter()
                    .filter(|p| !self.is_orchestrator_pane(p.id) && p.agent_chat_view().is_some())
                    .count()
            })
            .try_into()
            .unwrap_or(u32::MAX)
    }

    /// The worktree this window is currently showing. Test-only: a control
    /// command always names its target, so nothing in production asks.
    #[cfg(test)]
    pub(crate) fn control_active_lane(&self) -> LaneRef {
        self.active
    }

    /// Whether this window holds `target`. The control surface's question:
    /// its commands name a worktree that may live in any window, so the
    /// dispatcher asks each one rather than reaching into `lane_for`.
    pub(crate) fn control_has_lane(&self, target: LaneRef) -> bool {
        self.lane_for(target).is_some()
    }

    /// Whether this window is showing a worktree at all.
    ///
    /// A predicate, not a getter: the active worktree is resolved to a concrete
    /// handle in exactly one place — the adapter boundary, where
    /// `control_active_lane_offers` mints one — and everything downstream
    /// names its target. This exists only to keep two refusals apart while
    /// that resolution runs: nowhere to run is a different answer than no such
    /// flow.
    pub(crate) fn control_has_active_lane(&self) -> bool {
        self.lane_for(self.active).is_some()
    }

    /// Same, for a project.
    pub(crate) fn control_has_project(&self, project: ProjectId) -> bool {
        self.project_for(project).is_some()
    }

    /// Open another agent chat in an existing worktree.
    ///
    /// Activates the worktree first, because that is the only way daruda opens
    /// a pane: the runtime a pane is inserted into is the *active* one, and
    /// `finalize_chat_lane` does the same for the pane it makes. So this
    /// changes what is on screen — an agent's tool call moves the user's view.
    pub(crate) fn control_chat_new(
        &mut self,
        target: LaneRef,
        chat: crate::workspace::ChatOpen,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Result<PaneRef, ControlError> {
        let pane = self.control_insert_chat(target, chat, window, cx)?;
        // Revealing focuses the pane, which starts the session — so it is the
        // last step, the same split `open_agent_chat_pane_with_agent` uses.
        self.reveal_new_agent_chat_pane(pane, window, cx);
        Ok(PaneRef {
            workspace: self.uuid(),
            pane: pane.0,
        })
    }

    /// Everything [`Self::control_chat_new`] does except revealing the pane.
    ///
    /// Split out because revealing spawns a real ACP adapter, whose task
    /// outlives a test and then trips gpui's determinism assert in whichever
    /// test runs next — so a test can assert placement without a session.
    fn control_insert_chat(
        &mut self,
        target: LaneRef,
        chat: crate::workspace::ChatOpen,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Result<PaneId, ControlError> {
        // Every check *before* activating: revealing a worktree and then
        // refusing to open a pane in it leaves the user staring at an empty
        // state for a tool call that failed.
        let Some(lane) = self.lane_for(target) else {
            return Err(ControlError::TargetGone);
        };
        if lane.availability != crate::lane::availability::LaneAvailability::Present {
            return Err(ControlError::TargetGone);
        }
        let agent_id = self
            .resolve_chat_agent(&chat.agent)
            .map_err(|_| ControlError::AgentUnavailable)?;
        self.activate_lane(target, window, cx);
        let cwds = self.active_lane_cwds();
        self.insert_agent_chat_pane(agent_id, cwds, chat.mode, window, cx)
            .ok_or(ControlError::TargetGone)
    }

    /// The insert half of [`Self::control_chat_new`], for a test that must not
    /// start a session.
    #[cfg(test)]
    pub(crate) fn control_insert_chat_for_test(
        &mut self,
        target: LaneRef,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Result<PaneId, ControlError> {
        let chat = crate::workspace::ChatOpen::orchestrator_for_test();
        self.control_insert_chat(target, chat, window, cx)
    }

    /// The worktree-creation plan `git worktree add` needs, derived from a
    /// tool call's arguments.
    ///
    /// Separate from [`Self::control_lane_finalize`] because the step between
    /// them is blocking git I/O that has to run off the UI thread — the same
    /// shape the task workflow already uses.
    pub(in crate::workspace) fn control_lane_plan(
        &self,
        project: ProjectId,
        name: &str,
        base_ref: Option<String>,
    ) -> Result<crate::workspace::lane_ops::CreateWorktreePlan, ControlError> {
        // Validated here, before anything is spawned and before the approval
        // card quotes it: an agent-supplied name reaches both `git worktree
        // add -b` and a filesystem path, and the create form has always run it
        // through the same rules (`create_modal`'s `sanitize_branch_name`).
        // Letting git reject it instead would cost the user a tap and then
        // blame them for a mistake they did not make.
        let branch =
            daruda_core::git::sanitize_branch_name(name).ok_or(ControlError::LaneNameInvalid)?;
        let Some(repo_root) = self.project_for(project).map(|p| p.root.clone()) else {
            return Err(ControlError::TargetGone);
        };
        Ok(crate::workspace::lane_ops::CreateWorktreePlan {
            new_path: crate::workspace::lane_ops::lane_checkout_path(&repo_root, &branch),
            branch,
            repo_root,
            base_ref: self.resolve_lane_base_ref_for(project, base_ref),
            description: None,
            // No host picker on this path, so the lane stays at `Lane::git`'s
            // unanswered/Local default, exactly like a task-created one.
            session_host: None,
        })
    }

    /// Register a worktree that is already on disk, and report both handles.
    ///
    /// Delegates to `finalize_chat_lane`, which owns branch bookkeeping and
    /// the initial pane, so nothing here becomes a second way to make a lane.
    pub(in crate::workspace) fn control_lane_finalize(
        &mut self,
        plan: crate::workspace::lane_ops::CreateWorktreePlan,
        project: ProjectId,
        chat: crate::workspace::ChatOpen,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Result<(LaneRef, PaneRef), ControlError> {
        use crate::workspace::lane_ops::{FinalizeError, LaneReveal};
        let path = plan.new_path.clone();
        let pane = self
            .finalize_chat_lane(plan, project, chat, LaneReveal::Foreground, window, cx)
            .map_err(|e| match e {
                // The worktree is registered with no chat in it; the agent
                // the card named is not replaced by another, and the caller
                // is told where the worktree is.
                FinalizeError::AgentUnavailable { lane } => {
                    ControlError::AgentUnavailableWorktreeKept {
                        worktree: crate::control::result::LaneHandle::new(self.uuid(), lane),
                    }
                }
                // The checkout is on disk with no lane, so the caller is
                // told its path: a retry with the same name fails on it.
                FinalizeError::ProjectClosed => {
                    crate::workspace::control::lane_ops::Unregistered::ProjectClosed.at(path)
                }
            })?;
        Ok((
            self.active,
            PaneRef {
                workspace: self.uuid(),
                pane: pane.0,
            },
        ))
    }

    /// How many prompts one pane has waiting. `None` when the pane is gone,
    /// which is a different refusal from a full queue.
    ///
    /// Counts both queues: a paused prompt still has to drain before a new
    /// one does, so leaving it out would let the cap be bypassed by stopping.
    pub(crate) fn agent_chat_queue_depth(&self, pane: PaneId, cx: &App) -> Option<usize> {
        Some(self.agent_chat_view(pane)?.read(cx).queued_prompt_count())
    }

    /// Fill a pane's queue to `depth`, for the guard's test.
    #[cfg(test)]
    pub(crate) fn fill_prompt_queue_for_test(
        &mut self,
        pane: PaneId,
        depth: usize,
        cx: &mut Context<Self>,
    ) {
        let view = self.agent_chat_view(pane).expect("pane").clone();
        view.update(cx, |v, _| v.fill_queue_for_test(depth));
    }

    /// Send a prompt through the shared slash-aware funnel, preserving
    /// whether the phone or orchestrator authored it.
    ///
    /// The `None` arm is not a connection failure. Having already excluded a
    /// missing pane, the only way that funnel declines to dispatch is a local
    /// slash command it handled itself — today `/clear`, which *resets the
    /// session*. Reporting that as "sent" would hide a destroyed transcript,
    /// so it gets its own disposition.
    pub(crate) fn control_say(
        &mut self,
        pane: PaneId,
        text: String,
        origin: CommandOrigin,
        cx: &mut Context<Self>,
    ) -> Result<SendDisposition, ControlError> {
        if self.agent_chat_view(pane).is_none() {
            return Err(ControlError::TargetGone);
        }
        let dispatch = match origin {
            CommandOrigin::Phone => self.send_agent_prompt_text_from_phone(pane, text, cx),
            CommandOrigin::Orchestrator => {
                self.send_agent_prompt_text_from_orchestrator(pane, text, cx)
            }
        };
        match dispatch {
            Some(PromptDispatch::SentNow) => Ok(SendDisposition::Delivered),
            Some(PromptDispatch::Queued) => Ok(SendDisposition::Queued),
            Some(PromptDispatch::QueueFull) => Err(ControlError::QueueFull),
            Some(PromptDispatch::ReadOnly) => Err(ControlError::TargetReadOnly),
            Some(PromptDispatch::Unavailable) => Err(ControlError::TargetGone),
            None => Ok(SendDisposition::HandledLocally),
        }
    }

    /// What this pane's agent last said, bounded for a tool result.
    ///
    /// The *last* completed assistant text, not the whole transcript: the
    /// caller asked what came of a prompt, and an agent's closing message is
    /// that answer. Reading further back would hand over other turns' text
    /// nobody asked for.
    ///
    /// A still-streaming message does not count as said. This surface can be
    /// called mid-turn, so it needs the filter that
    /// `remote_completion_parts` does not: that one runs only at the
    /// completion tee, where nothing is in flight. Reporting half a sentence
    /// as the agent's answer is the worse of the two failures — a caller
    /// wanting the answer to its *own* prompt has `daruda_chat_ask`, and one
    /// checking progress has `activity`.
    pub(crate) fn control_read(
        &self,
        pane: PaneId,
        cx: &App,
    ) -> Result<Option<String>, ControlError> {
        let Some(view) = self.agent_chat_view(pane) else {
            return Err(ControlError::TargetGone);
        };
        Ok(last_assistant_text(view.read(cx)).and_then(|t| bound_agent_text(&t)))
    }

    /// The agent chat a phone message falls back to when nothing names a
    /// target: the active lane's focused pane when that pane is a chat,
    /// otherwise that lane's only chat.
    ///
    /// Deliberately narrow. Two chats with focus on neither is ambiguous, and
    /// guessing there would start a turn in the wrong agent — worse than
    /// telling the sender to pick. The orchestrator is excluded for the same
    /// reason `/list` excludes it: the phone is never shown it, so it must not
    /// be reached by accident either.
    pub(crate) fn fallback_agent_chat(&self) -> Option<PaneRef> {
        let runtime = self.main_area.runtimes.get(&self.active)?;
        let mut chats = runtime
            .panes
            .iter()
            .filter(|p| p.agent_chat_view().is_some() && !self.is_orchestrator_pane(p.id));
        let focused = runtime.focused_pane_id;
        let pane = match chats.clone().find(|p| p.id == focused) {
            Some(p) => p.id,
            None => {
                let only = chats.next()?;
                chats.next().is_none().then_some(only.id)?
            }
        };
        Some(PaneRef {
            workspace: self.uuid(),
            pane: pane.0,
        })
    }

    /// Stop whatever this pane has in flight. `cancel_agent_turn_if_active`
    /// owns the settle edge and the completion firing, so nothing here
    /// duplicates the activity state machine.
    pub(crate) fn control_stop(
        &mut self,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) -> Result<StopDisposition, ControlError> {
        if self.agent_chat_view(pane).is_none() {
            return Err(ControlError::TargetGone);
        }
        if self.cancel_agent_turn_if_active(pane, cx) {
            Ok(StopDisposition::Stopped)
        } else {
            Ok(StopDisposition::AlreadyIdle)
        }
    }
}

/// The last assistant message this pane finished saying.
///
/// Skips an empty one for the reason every other reader does — it would put a
/// blank body under a header — and a streaming one because it is not finished.
fn last_assistant_text(view: &AgentChatView) -> Option<String> {
    view.items().iter().rev().find_map(|item| match item {
        daruda_acp::ChatItem::AssistantText {
            text,
            streaming: false,
            ..
        } if !text.trim().is_empty() => Some(text.clone()),
        _ => None,
    })
}

/// The single conversion between the workspace-private activity state and the
/// control surface's own enum. Keeping it here is what lets
/// `daruda_control_types::result` stay outside `crate::workspace`.
fn map_activity(state: ActivityState) -> Activity {
    match state {
        ActivityState::Idle => Activity::Idle,
        ActivityState::Working => Activity::Working,
        ActivityState::AwaitingPermission => Activity::AwaitingPermission,
        ActivityState::AwaitingAnswer => Activity::AwaitingAnswer,
    }
}

/// Whether the pane can be talked to. A dormant `Idle` has no session yet and
/// a phone prompt would only wake it on the desktop's terms, so it reports
/// `Unavailable` rather than a healthy idle.
fn map_health(status: &AgentSessionStatus) -> Health {
    match status {
        AgentSessionStatus::Error { .. } => Health::Error,
        AgentSessionStatus::Idle => Health::Unavailable,
        AgentSessionStatus::PreparingRuntime(_)
        | AgentSessionStatus::Connecting
        | AgentSessionStatus::Handshaking(_)
        | AgentSessionStatus::Connected => Health::Ok,
    }
}

/// The pane's last-activity stamp as unix seconds. The view keeps it as
/// RFC 3339 for display; a control result is consumed by machines as often as
/// by people, so it carries the numeric form.
fn last_activity_unix(view: &AgentChatView) -> Option<u64> {
    let raw = view.session_updated_at()?;
    let parsed = chrono::DateTime::parse_from_rfc3339(raw).ok()?;
    u64::try_from(parsed.timestamp()).ok()
}

#[cfg(test)]
mod tests;
