//! How an approval card names a task's flow: the file it resolved to, the
//! permission modes its agents run under, and whether it takes the prompt.

use std::path::{Path, PathBuf};

use daruda_store::project::ProjectUuid;
use daruda_store::tasks::{TaskFlow, TaskRunIn};

use crate::workspace::Workspace;

/// How an approval names a task's flow, and whether the flow is given the
/// task's prompt — which the card must then quote, since the flow's agents
/// receive it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TaskFlowApproval {
    pub summary: String,
    /// True unless the flow was found and declares no input for the prompt:
    /// a flow found only once the card is answered still takes it.
    pub takes_prompt: bool,
    /// The file `summary` was read from; `None` when the flow was not found
    /// or could not be read.
    pub file: Option<FlowFileSeen>,
}

/// A flow file as one read saw it: where the task's flow name resolved and
/// a SHA-256 digest of the bytes there, with every flow it includes found
/// the same way. A start a card approved compares this, so a flow — or one
/// it includes — edited, or shadowed by another file of that name, after
/// the card named its modes is refused rather than run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlowFileSeen {
    path: PathBuf,
    digest: [u8; 32],
    included: Vec<crate::workspace::flow::include::IncludeSeen>,
}

impl FlowFileSeen {
    /// Read `path`, and expand it under `profile` from `sources`, once: what
    /// was seen, and what that same read says of the flow's agents. `None`
    /// when the file cannot be read.
    fn read(
        path: &Path,
        profile: Option<&str>,
        sources: Option<&crate::workspace::flow::paths::FlowSources>,
    ) -> Option<(Self, FlowAgents)> {
        use sha2::{Digest as _, Sha256};
        let bytes = std::fs::read(path).ok()?;
        // A run reads its flow as UTF-8 and refuses anything else; decoded
        // leniently here, a card would name the modes of a flow never started.
        let (modes, included) = match (std::str::from_utf8(&bytes), sources) {
            (Err(_), _) => (FlowAgents::DoesNotLoad, Vec::new()),
            (Ok(text), Some(sources)) => {
                let recording = crate::workspace::flow::include::RecordingSources::new(sources);
                let modes = permission_modes(daruda_flow::load_with(text, profile, &recording));
                (modes, recording.into_seen())
            }
            (Ok(text), None) => (
                permission_modes(daruda_flow::load(text, profile)),
                Vec::new(),
            ),
        };
        let seen = Self {
            path: path.to_path_buf(),
            digest: Sha256::digest(&bytes).into(),
            included,
        };
        Some((seen, modes))
    }
}

impl Workspace {
    /// How an approval names `flow`, run as a task of `project` per
    /// `run_in`: the flow, its profile, and the permission modes its agents
    /// run under. A flow that cannot be found is named as the task names it.
    pub(in crate::workspace) fn task_flow_approval(
        &self,
        project: ProjectUuid,
        run_in: &TaskRunIn,
        base: Option<&Path>,
        flow: &TaskFlow,
    ) -> TaskFlowApproval {
        use crate::control::exec::quoted_title;
        use crate::surface::strings::control as s;
        let Ok(target) = self.resolve_task_flow(project, run_in, base, flow) else {
            return TaskFlowApproval {
                summary: s::approval_task_as_flow_unresolved(quoted_title(&flow.name)),
                takes_prompt: true,
                file: None,
            };
        };
        let read = self.read_task_flow(project, run_in, base, &target);
        // A file that cannot be read cannot be run either.
        let modes = match read.as_ref().map(|(_, agents)| agents) {
            Some(FlowAgents::Modes(modes)) if !modes.is_empty() => {
                s::approval_flow_modes(modes_phrase(modes))
            }
            // A flow of commands alone has no agent to give a mode to.
            Some(FlowAgents::Modes(_)) => s::approval_flow_no_agents(),
            Some(FlowAgents::DoesNotLoad) | None => s::approval_flow_does_not_load(),
        };
        // The file name and profile are the flow's own text, quoted like
        // any other a card names.
        let label = quoted_title(&target.label);
        let summary = match &target.profile {
            Some(profile) => s::approval_task_as_flow_profile(label, quoted_title(profile), &modes),
            None => s::approval_task_as_flow(label, &modes),
        };
        TaskFlowApproval {
            summary,
            takes_prompt: target.input.is_some(),
            file: read.map(|(seen, _)| seen),
        }
    }

    /// The file `flow` resolves to for a task of `project` that runs per
    /// `run_in`, as [`Self::task_flow_approval`] reads it for a card; `None`
    /// when it does not resolve or cannot be read.
    pub(in crate::workspace) fn task_flow_file(
        &self,
        project: ProjectUuid,
        run_in: &TaskRunIn,
        base: Option<&Path>,
        flow: &TaskFlow,
    ) -> Option<FlowFileSeen> {
        let target = self.resolve_task_flow(project, run_in, base, flow).ok()?;
        self.read_task_flow(project, run_in, base, &target)
            .map(|(seen, _)| seen)
    }

    /// The one read both of the above make, so the card and the start hash
    /// the same files: the flow's, and those it includes, found from the
    /// scopes the flow's own name was found in — where the run will look.
    fn read_task_flow(
        &self,
        project: ProjectUuid,
        run_in: &TaskRunIn,
        base: Option<&Path>,
        target: &super::TaskFlowTarget,
    ) -> Option<(FlowFileSeen, FlowAgents)> {
        let sources = self.task_flow_sources(project, run_in, base);
        FlowFileSeen::read(&target.path, target.profile.as_deref(), sources.as_ref())
    }
}

/// How many of a flow's distinct permission modes a card quotes; the rest
/// are counted. Bounds the card when a flow names many, so it still fits
/// one phone message, while a count says there is more to read.
const FLOW_MODES_QUOTED: usize = 4;

/// What one read of a flow says of its agents.
#[derive(Clone, Debug, PartialEq, Eq)]
enum FlowAgents {
    /// The flow loads: the modes its agents run under, empty for a flow of
    /// commands alone.
    Modes(Vec<Option<String>>),
    /// The flow does not load as read for the card. Saying "no agents"
    /// instead would describe a run that will not happen. Not "refused":
    /// a task in a new worktree loads that worktree's copy, which can differ.
    DoesNotLoad,
}

/// The permission modes the agents of a loaded flow run under, each once,
/// in node order; `None` for a node that names none and so runs in the
/// agent's own default. A new flow defaults to `bypassPermissions`, so an
/// approval says it rather than leave it to be found out.
fn permission_modes(loaded: Result<daruda_flow::LoadedFlow, daruda_flow::FlowError>) -> FlowAgents {
    let Ok(loaded) = loaded else {
        return FlowAgents::DoesNotLoad;
    };
    let mut modes: Vec<Option<String>> = Vec::new();
    for node in &loaded.flow().nodes {
        if let daruda_flow::model::NodeKind::Agent(body) = &node.kind
            && !modes.contains(&body.agent.mode)
        {
            modes.push(body.agent.mode.clone());
        }
    }
    FlowAgents::Modes(modes)
}

/// `modes` as a card lists them. Each is the flow file's text, which an
/// agent can edit, so each is quoted as a title is: one bounded line whose
/// quote marks and hidden characters cannot pass for the card's own words.
fn modes_phrase(modes: &[Option<String>]) -> String {
    use crate::surface::strings::control as s;
    let mut shown: Vec<String> = modes
        .iter()
        .take(FLOW_MODES_QUOTED)
        .map(|mode| match mode {
            Some(mode) => crate::control::exec::quoted_title(mode),
            None => s::approval_mode_agent_default(),
        })
        .collect();
    let more = modes.len().saturating_sub(FLOW_MODES_QUOTED);
    if more > 0 {
        shown.push(s::approval_flow_modes_more(more));
    }
    shown.join(", ")
}

#[cfg(test)]
mod tests;
