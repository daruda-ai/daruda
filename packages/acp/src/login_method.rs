//! Login methods the agent advertises at `initialize`, and the shell command
//! each one runs.
//!
//! The agent lists these only when the client opts in (see
//! `session::client_capabilities`), and *which* it lists depends on where it
//! decided it is running. Locally it offers two — a subscription login and an
//! Anthropic Console login — and **they bill differently**: the first spends a
//! plan the user already pays for, while the second starts per-token billing
//! that only shows up on a later invoice. That difference is the reason this
//! is a typed model rather than a passthrough of the wire shape: a host that
//! compares id strings at the call site will eventually lose it; a host that
//! matches on [`LoginMethodKind`] cannot.
//!
//! An agent that detected it is running remotely replaces both with a single
//! interactive one, under an id of its own. A host that only knows the local
//! pair therefore reports the *only* way a remote user can sign in as a method
//! of unknown billing — which is why the remote id is recognized here too.
//!
//! The runnable command comes from the vendor-private
//! `_meta["terminal-auth"]` block, which carries the interpreter the agent is
//! actually running on plus the resolved adapter path. It is not in the ACP
//! spec, so a method without it is normal rather than an error — the host
//! falls back to deriving the command itself.
//!
//! Input is the SDK's typed `AuthMethod`, not the raw JSON: `schema::v1` reads
//! the agent's shape as-is, and taking it typed means an SDK upgrade that stops
//! matching is a compile error here rather than an empty list at runtime (the
//! `auth_methods` field skips what it cannot parse, silently).

use agent_client_protocol::v1::schema::AuthMethod;

/// How a login method bills, which decides how prominently a host may offer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginMethodKind {
    /// Signs into a plan the user already pays for. The safe default.
    Subscription,
    /// Starts per-token API billing. A host must say so before running it.
    MeteredApi,
    /// Hands the user the agent's own interactive sign-in and lets them choose
    /// inside it. What an agent running on a remote host advertises — and the
    /// only method it advertises, so a host that refuses to offer it leaves
    /// that user no way in at all.
    ///
    /// Safe to offer without a billing warning, for the opposite reason to
    /// [`Self::Subscription`]: any billing choice is made by the user, in
    /// front of them, rather than by a host on their behalf.
    Interactive,
    /// A method this build does not recognize. Billing is unknown, so it is
    /// **not** safe to offer alongside the others by default — an agent that
    /// adds a metered method later would otherwise be surfaced as if it were
    /// free.
    Unrecognized(String),
}

impl LoginMethodKind {
    /// Classify by the agent's method id.
    #[must_use]
    pub fn from_id(id: &str) -> Self {
        match id {
            "claude-ai-login" => Self::Subscription,
            "console-login" => Self::MeteredApi,
            // Advertised only by an agent that detected it is running
            // remotely, in place of the pair above.
            "claude-login" => Self::Interactive,
            other => Self::Unrecognized(other.to_owned()),
        }
    }

    /// Whether a host may offer this without an explicit billing warning.
    /// False for anything metered or unknown — the caller must either add the
    /// warning or leave it out.
    #[must_use]
    pub fn is_safe_default(&self) -> bool {
        matches!(self, Self::Subscription | Self::Interactive)
    }
}

/// One advertised way to sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginMethod {
    /// The agent's method id, kept for diagnostics and round-tripping.
    pub id: String,
    /// The agent's own label. English, and not localizable — a host shows its
    /// own string and uses this only as a fallback.
    pub name: String,
    pub kind: LoginMethodKind,
    /// Interpreter + argv from `_meta["terminal-auth"]`, when the agent
    /// supplied it. `None` means the host must derive the command itself.
    pub command: Option<TerminalCommand>,
}

/// A directly executable command: a program and its arguments, already
/// resolved by the agent (no `npx` re-resolution, no guessing which Node.js).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCommand {
    pub program: String,
    pub args: Vec<String>,
}

impl TerminalCommand {
    /// Render as a single shell line, quoting every word.
    ///
    /// Quoting is not cosmetic here: the agent's own paths routinely contain
    /// spaces (`~/Library/Application Support/…`), so joining on a space
    /// produces a line that runs the wrong program — or, with a hostile path,
    /// a different one entirely.
    #[must_use]
    pub fn to_shell_line(&self) -> String {
        let mut words = Vec::with_capacity(self.args.len() + 1);
        words.push(self.program.as_str());
        words.extend(self.args.iter().map(String::as_str));
        shell_words::join(words)
    }
}

/// Read the advertised methods off an `initialize` response.
///
/// The SDK has already dropped anything it could not read — `auth_methods` is
/// deserialized with `VecSkipError` — so this never rejects an entry: an id and
/// a name are guaranteed, and only the vendor-private command is optional.
///
/// The ACP method *type* is deliberately not filtered on. Which login a host
/// may offer is decided by [`LoginMethodKind`], read from the id; a method
/// arriving as some other type still bills the same way.
#[must_use]
pub fn parse_login_methods(auth_methods: &[AuthMethod]) -> Vec<LoginMethod> {
    auth_methods.iter().map(parse_one).collect()
}

fn parse_one(method: &AuthMethod) -> LoginMethod {
    let id = method.id().0.to_string();
    let kind = LoginMethodKind::from_id(&id);
    LoginMethod {
        id,
        name: method.name().to_owned(),
        kind,
        command: parse_terminal_command(method),
    }
}

/// `_meta["terminal-auth"] = { command, args }`. Absent on an agent that did
/// not see the companion `_meta` flag, so this returns `None` rather than
/// treating it as malformed.
fn parse_terminal_command(method: &AuthMethod) -> Option<TerminalCommand> {
    let block = method.meta()?.get(crate::session::TERMINAL_AUTH_META_KEY)?;
    let program = block.get("command")?.as_str()?.to_owned();
    let args = block
        .get("args")?
        .as_array()?
        .iter()
        .map(|a| a.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    Some(TerminalCommand { program, args })
}

#[cfg(test)]
mod tests;
