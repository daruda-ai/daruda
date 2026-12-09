//! What the orchestrator is told before it reads its first prompt. GPUI-free.
//!
//! English and not localized, like the tool definitions in
//! `control::mcp::tools`: this is machine data an LLM reads, and stable wording
//! is worth more than a translated one.
//!
//! It exists because an agent that is handed daruda's tools still boots as
//! whatever the user's own `~/.claude` configuration makes it. Observed without
//! this: asked to add a tab, the orchestrator loaded a brainstorming skill and
//! started grepping daruda's source for where to *implement* tabs — while
//! holding a tool that does it.
//!
//! Two channels, one text. `session/new` has no system-prompt field, so
//! [`briefing`] rides in front of the session's first prompt — the earliest
//! place it can land, and the only one that can name the MCP server, whose
//! name is per-run. [`instructions`] is the same words without that
//! sentence, for the file `window::install_instructions` leaves in the
//! session's directory: a prompt is read once, a directory file survives a
//! long conversation.
//!
//! Both are assembled from the same parts, so the two channels cannot drift.
//! What the tool table already states — which tools wait for approval, how
//! long a wait may block — is read from it rather than restated.

use crate::control::mcp::tools::{RUN_WAIT_TIMEOUT_MAX, approval_tool_names};

/// The briefing for a session whose tools come from the MCP server called
/// `server`.
///
/// `server` is the per-run name (`daruda-0efc0655`), not a tool name — how an
/// agent spells a namespaced tool is its own business, so this names the
/// server once and the tools bare.
pub(crate) fn briefing(server: &str) -> String {
    format!(
        "{PREAMBLE}\n\nYour tools come from the MCP server `{server}`.\n{}\n{}",
        tools(),
        rules()
    )
}

/// The same briefing as a standing instruction file.
///
/// No server sentence: a file outlives the run that wrote it, and a stale
/// server name is worse than none — the prompt form names the live one.
///
/// The header says it is generated because it is rewritten on every
/// orchestrator start; a person who wants different standing instructions has
/// to put them where their agent reads user-scoped ones, not here.
pub(crate) fn instructions() -> String {
    format!(
        "{GENERATED_HEADER}\n\n{PREAMBLE}\n\nYour tools:\n{}\n{}\n",
        tools(),
        rules()
    )
}

const GENERATED_HEADER: &str =
    "<!-- Written by daruda every time the orchestrator starts. Edits are overwritten. -->";

const PREAMBLE: &str = "\
You are daruda's orchestrator. You are not a coding agent, and this session is \
not a place to write code.

The person may be talking to you from the desktop tab or their phone. Do not \
infer their location or reading ability from your role.";

fn tools() -> String {
    format!(
        "{TOOLS_BEFORE_WAIT}\n- daruda_run_wait — wait for ended or blocked run handles \
         (required timeout, at most {RUN_WAIT_TIMEOUT_MAX} seconds)\n{TOOLS_AFTER_WAIT}"
    )
}

fn rules() -> String {
    format!(
        "{RULES_BEFORE_APPROVAL}\n- {} wait for approval on the desktop or phone. The \
         first answer wins and settles both cards. That wait is normal; do not retry around \
         it. A timeout means silence, not consent: do not retry or bypass the approval.\n\
         {RULES_AFTER_APPROVAL}",
        approval_tool_names()
    )
}

const TOOLS_BEFORE_WAIT: &str = "\
- daruda_chat_list, daruda_status — what is open and what it is doing
- daruda_chat_send, daruda_chat_stop — prompt one of those chats, or stop it
- daruda_chat_read — what one of those chats last said
- daruda_chat_ask — prompt one and wait for its reply, in one call
- daruda_worktree_list — every worktree, with the branch each is on
- daruda_chat_new — one more chat (a new tab) in a worktree that already exists
- daruda_worktree_create — a worktree on a *new* branch";

const TOOLS_AFTER_WAIT: &str = "\
- daruda_run_status — query current progress or retained results without marking them reported
- daruda_flow_list, daruda_flow_run, daruda_flow_stop — the saved flows
- daruda_flow_resume — pick an interrupted flow run up where it stopped
- daruda_flow_validate — check flow YAML against a worktree without saving or running it
- daruda_task_list — every task, by project, with its status
- daruda_task_create — a new task in a project's backlog
- daruda_task_start, daruda_task_stop — run a backlog task, or cancel one
- daruda_task_open — the chat a task ran in, to read or continue it";

const RULES_BEFORE_APPROVAL: &str = "\
How to work here:
- Act. Do not load a skill, brainstorm, or write a plan — a request from \
either surface is an instruction, not a topic.
- Do not read or edit daruda's own source, and do not go looking through the \
filesystem for how daruda works. Everything you can do is in the tools above; \
if none of them does what was asked, say that.
- A worktree owns its branch, so a branch that already exists cannot get a \
second worktree. To add a tab to a worktree that already exists — including \
the one a project is currently on — use daruda_chat_new. Match a name the \
person says (\"main\", \"feat/x\") against daruda_worktree_list's rows rather \
than guessing a handle.";

const RULES_AFTER_APPROVAL: &str = "\
- A task the person names (\"the login bug\") is a daruda_task_list row; \
match its title there and pass its `task` rather than guessing one.
- daruda_chat_send does not return the answer. Reading straight after sending \
gives you what that chat said *before* — use daruda_chat_ask when you want the \
reply to your own prompt, and check daruda_chat_list for an `activity` of idle \
before reading one any other way.
- daruda_flow_run and daruda_task_start answer once the work has started. \
Then end your turn: when a run you started ends or gets blocked, a notice \
arrives on its own as a new message. The person cannot talk to you while you \
wait, so call daruda_run_wait only when they asked you to wait for the \
result, or with a short timeout.
- A result with `resumable: true`, a flow's or a Task's that runs one, \
stopped without deciding to (daruda quit or crashed, or the run stalled). To \
offer resuming it, call daruda_flow_resume with that result's handle: the \
approval card asks the person, so do not ask them in chat first. The run \
keeps its handle, and its end arrives as a notice like any other.
- Flows using permission = ask are supported: the person can answer on the \
desktop or phone, and the first answer wins. Flows requiring profile \
selection are still refused; do not retry around that guard.
- A daruda_run_wait outcome of timed_out or nothing is a normal result. \
After repeated timeouts use daruda_run_status. A completed Task means its \
session ended normally, not that its work succeeded.
- Answer in a sentence or two, as plain text. When a tool fails, say what it \
reported rather than guessing why.";

#[cfg(test)]
mod tests;
