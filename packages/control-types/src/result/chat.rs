//! What a chat command answers with: a pane's state, the listing, and what
//! became of a prompt sent to one.

use serde::{Deserialize, Serialize};

use crate::PaneRef;

/// A pane's live agent activity.
///
/// Deliberately a separate type from `AgentChatView`'s `ActivityState`, which
/// is private to the app's `workspace` module. Widening that visibility would
/// break the encapsulation `scripts/lint-agent-activity.sh` protects; the
/// single conversion lives in the app's `workspace::control::ops`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Idle,
    Working,
    AwaitingPermission,
    /// The agent asked the person a question mid-turn and waits on it.
    AwaitingAnswer,
}

/// Whether the pane can be talked to at all. Distinct from [`Activity`] —
/// a pane with no session is neither working nor meaningfully idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    Ok,
    Error,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSummary {
    pub target: PaneRef,
    /// Catalog id of the agent this pane runs — the same handle
    /// `daruda_chat_new` takes, so a caller can open another chat under an
    /// agent it read here rather than guessing the id from a display name.
    pub agent: String,
    /// Display name for [`Self::agent`]. Carried beside the id because an
    /// adapter rendering for a person cannot reach the catalog to map one to
    /// the other.
    pub agent_name: String,
    pub is_active_lane: bool,
    pub activity: Activity,
    pub health: Health,
    /// The lane this pane sits in has activity the user has not looked at.
    /// Lane-scoped because that is where daruda tracks the signal.
    pub unread: bool,
    /// The agent-authored session title, flattened to one bounded line by
    /// [`crate::agent_text::sanitize_title`] at construction — it is
    /// agent-authored and otherwise unbounded, so every consumer, not just a
    /// phone screen, gets it capped.
    /// `None` = a session that has not titled itself yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_activity: Option<u64>,
    /// The name the user gave the pane's tab; `None` when they gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneGroup {
    pub name: String,
    pub chats: Vec<ChatSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectGroup {
    pub name: String,
    pub lanes: Vec<LaneGroup>,
}

/// Windows are the outermost group because the same project can be open in
/// two of them; without this axis their rows are indistinguishable by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGroup {
    pub index: u32,
    pub projects: Vec<ProjectGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub windows: Vec<WindowGroup>,
    /// Rows the *adapter* dropped to fit its own message budget. The executor
    /// never truncates, so it always reports `0`; the field exists so a
    /// rendered listing can say how much it left out without inventing a
    /// second channel for it.
    pub omitted: u32,
}

/// A prompt that reached a busy pane waits behind the turn in flight. Saying
/// only "sent" would read as a hang on the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendDisposition {
    Delivered,
    Queued,
    /// The text was a local slash command the pane handled itself (`/clear`),
    /// so it never reached the agent. An `Ok` variant because it is a normal
    /// outcome — and a named one because `/clear` *resets the session*, which
    /// a reply saying "sent" would hide.
    HandledLocally,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopDisposition {
    Stopped,
    AlreadyIdle,
}

/// What a prompt sent with `daruda_chat_ask` came back with.
///
/// An enum rather than an `Option<String>` beside a flag: "said nothing",
/// "not finished", "went behind another turn" and "failed" are four different
/// things a caller acts on differently, and a text field plus a boolean can
/// spell combinations none of them mean.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PaneAnswer {
    /// What the turn this prompt started ended up saying.
    Text { text: String },
    /// The turn finished without producing any text — all tool calls.
    NoAnswer,
    /// The turn ended in an error. Whatever it managed to say is in the chat;
    /// this call has no answer to give.
    Failed,
    /// Somebody stopped the turn — a person at the desk, or another surface.
    /// Its own state rather than `Text`: the transcript *does* hold whatever
    /// had been written by then, and handing that back as the reply would
    /// present a cut-off sentence as the agent's answer.
    Interrupted {
        /// Absent on the wire means a person or another surface stopped it.
        #[serde(default)]
        cause: InterruptCause,
    },
    /// The prompt went behind a turn already in flight, so this call is not
    /// the one that will see its reply. Read it later.
    Queued,
    /// The turn outlived the wait and is still going. Not a failure — read it
    /// later.
    StillWorking,
}

/// Who cut an interrupted turn. A caller that sees `ExtraUsage` should not
/// re-send to that chat: the next reply would bill and be stopped again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum InterruptCause {
    /// A person at the desk, or another surface.
    #[default]
    User,
    /// daruda's extra-usage auto-stop: the plan limit ran out.
    ExtraUsage {
        /// When the limit resets, in unix seconds, when the agent said.
        resets_at: Option<i64>,
    },
}

/// What became of a `/daruda` prompt. The answer arrives later from the
/// orchestrator pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskDisposition {
    /// This request started the orchestrator, so the answer waits on its ACP
    /// handshake too.
    Connecting,
    /// On the wire now.
    Sent,
    /// Behind a turn the orchestrator already had in flight.
    Queued,
    /// The pane handled a local slash command, so no agent answer will follow.
    HandledLocally,
}

/// Collapse orchestrator startup and prompt delivery into one phone-facing
/// status.
pub fn ask_disposition(connecting: bool, send: SendDisposition) -> AskDisposition {
    match (send, connecting) {
        (SendDisposition::HandledLocally, _) => AskDisposition::HandledLocally,
        (_, true) => AskDisposition::Connecting,
        (SendDisposition::Delivered, false) => AskDisposition::Sent,
        (SendDisposition::Queued, false) => AskDisposition::Queued,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefSummary {
    pub working: u32,
    pub awaiting_permission: u32,
    /// Chats whose agent asked the person a question and waits on it.
    #[serde(default)]
    pub awaiting_answer: u32,
    pub error: u32,
    /// Open agent-chat panes across every window.
    pub total: u32,
}
