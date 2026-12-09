//! ACP failure classification and the remedy each class implies.
//!
//! A failed ACP exchange arrives as a JSON-RPC error whose *code* and *data*
//! say what went wrong; the host needs that to decide what to offer the user.
//! [`AcpFailure::classify`] reads both and the SDK's EOF discriminator, never the human-readable
//! message — the adapter documents `data.errorKind` as "a convention for ACP
//! clients to dispatch on without having to pattern-match the human-readable
//! message text", and message text is not stable across adapter releases.
//!
//! Two protocol shapes carry authentication failures, and **their remedies are
//! opposite**:
//!
//! - `-32000` ([`ErrorCode::AUTH_REQUIRED`]) — the agent CLI is asking to be
//!   logged in again. Re-login is exactly the fix.
//! - `-32603` with `data.errorKind = "oauth_org_not_allowed"` — the
//!   organization blocks subscription access. Re-login changes nothing; the
//!   user needs an API key or an administrator.
//!
//! So "auth failed → offer re-login" is wrong as a single rule. Callers read
//! [`AcpFailure::remedy`] instead of inspecting the class directly.
//!
//! The `errorKind` strings are wire constants of the Claude Agent SDK
//! (`SDKAssistantMessageError`); this module is their designated home. The set
//! is closed *per SDK version* but grows across versions, so
//! [`FailureKind::Other`] keeps an unknown value renderable instead of
//! swallowing it.

use agent_client_protocol::{Error as AcpProtocolError, ErrorCode, is_incoming_transport_closed};

use crate::node::NodeError;

/// What the host can offer the user for a given failure.
///
/// `Retry`'s *action* is deliberately not encoded here: retrying a terminal
/// session error means reconnecting, while retrying a turn error means
/// re-sending the prompt. The event that carried the failure decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remedy {
    /// Signing in again fixes this.
    Reauthenticate,
    /// Transient — the same request may succeed.
    Retry,
    /// Fixable inside the app's own settings.
    Configure,
    /// Only actionable outside the app (administrator, billing, manual
    /// install). Show the guidance; offer no button that pretends otherwise.
    ExternalAction,
    /// Nothing to offer — render the message and stop.
    NoneAvailable,
}

/// Mirror of the Claude Agent SDK's `SDKAssistantMessageError`, which the
/// adapter forwards verbatim as `data.errorKind`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureKind {
    AuthenticationFailed,
    OauthOrgNotAllowed,
    Billing,
    RateLimit,
    Overloaded,
    ServerError,
    InvalidRequest,
    ModelNotFound,
    MaxOutputTokens,
    Unknown,
    /// A value this build does not know — a newer SDK than the one this
    /// mapping was written against. Kept whole so the host can still show it.
    Other(String),
}

impl FailureKind {
    /// Parse a wire `errorKind`. Unknown values become [`Self::Other`] rather
    /// than an error: the SDK adds variants between releases, and dropping one
    /// would silently downgrade a classifiable failure to an opaque one.
    #[must_use]
    pub fn from_wire(value: &str) -> Self {
        match value {
            "authentication_failed" => Self::AuthenticationFailed,
            "oauth_org_not_allowed" => Self::OauthOrgNotAllowed,
            "billing_error" => Self::Billing,
            "rate_limit" => Self::RateLimit,
            "overloaded" => Self::Overloaded,
            "server_error" => Self::ServerError,
            "invalid_request" => Self::InvalidRequest,
            "model_not_found" => Self::ModelNotFound,
            "max_output_tokens" => Self::MaxOutputTokens,
            "unknown" => Self::Unknown,
            other => Self::Other(other.to_owned()),
        }
    }

    #[must_use]
    pub fn remedy(&self) -> Remedy {
        match self {
            Self::AuthenticationFailed => Remedy::Reauthenticate,
            // Re-login cannot lift an organization policy or settle a bill.
            Self::OauthOrgNotAllowed | Self::Billing => Remedy::ExternalAction,
            Self::RateLimit | Self::Overloaded | Self::ServerError => Remedy::Retry,
            Self::InvalidRequest | Self::ModelNotFound => Remedy::Configure,
            Self::MaxOutputTokens | Self::Unknown | Self::Other(_) => Remedy::NoneAvailable,
        }
    }
}

/// Which node-provisioning step failed.
///
/// [`NodeError`] itself is not carried: it derives neither `Clone` nor
/// `PartialEq`, and this type ends up inside the chat render model, which
/// needs both. The variant plus [`NodeError`]'s own `Display` text (already
/// written to name the remedy) is everything the host needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    UnsupportedPlatform,
    Download,
    Checksum,
    Extract,
}

impl RuntimeKind {
    #[must_use]
    pub fn remedy(self) -> Remedy {
        match self {
            // The user has to install Node.js themselves.
            Self::UnsupportedPlatform => Remedy::ExternalAction,
            Self::Download | Self::Extract => Remedy::Retry,
            // A checksum mismatch is an integrity signal, not a hiccup.
            // Offering "try again" would train the user to click past it.
            Self::Checksum => Remedy::NoneAvailable,
        }
    }
}

/// A classified ACP failure. Every variant carries the message the user sees,
/// so the host never has to reach back into protocol types to render one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpFailure {
    /// The adapter's transport closed, with or without a pending request.
    TransportClosed { message: String },
    /// Installing a supported npm adapter failed before ACP could start.
    AdapterInstall {
        kind: crate::preparation::PreparationKind,
        message: String,
    },
    /// `-32000` — the agent asked to be authenticated again.
    AuthRequired { message: String },
    /// `data.errorKind` named a category.
    Categorized { kind: FailureKind, message: String },
    /// Provisioning the Node.js runtime failed before the agent ever ran.
    Runtime { kind: RuntimeKind, message: String },
    /// Neither a known code nor an `errorKind` — including host-synthesized
    /// failures that never came from the wire at all.
    Unclassified { message: String },
    /// The turn ended without error but before the answer was done. The wire
    /// calls this a completion, so it is the host that names it a failure.
    Stopped(crate::stop_reason::EarlyStop),
}

impl AcpFailure {
    /// Classify by the SDK's transport discriminator, code, and `errorKind`.
    ///
    /// The message is built from [`AcpProtocolError::message`] and the
    /// `data.details` string rather than its `Display`, which appends a
    /// pretty-printed copy of `data` — that is how a raw `{"errorKind": …}`
    /// blob ends up in front of users today. The structure now lives in the
    /// returned value instead.
    #[must_use]
    pub fn classify(error: &AcpProtocolError) -> Self {
        let message = message_with_details(error);
        if is_incoming_transport_closed(error) {
            return Self::TransportClosed { message };
        }
        if matches!(error.code, ErrorCode::AUTH_REQUIRED) {
            return Self::AuthRequired { message };
        }
        match error_kind(error) {
            Some(kind) => Self::Categorized { kind, message },
            None => Self::Unclassified { message },
        }
    }

    /// Classify a runtime-provisioning failure. `NodeError`'s `Display` is
    /// already user-facing, so it becomes the message verbatim.
    #[must_use]
    pub fn from_node_error(error: &NodeError) -> Self {
        let kind = match error {
            NodeError::Canceled => {
                return Self::AdapterInstall {
                    kind: crate::preparation::PreparationKind::Canceled,
                    message: error.to_string(),
                };
            }
            NodeError::UnsupportedPlatform(_) => RuntimeKind::UnsupportedPlatform,
            NodeError::Download(_) => RuntimeKind::Download,
            NodeError::Checksum { .. } => RuntimeKind::Checksum,
            NodeError::Extract(_) => RuntimeKind::Extract,
        };
        Self::Runtime {
            kind,
            message: error.to_string(),
        }
    }

    /// A failure the host raised itself, with no protocol error behind it.
    #[must_use]
    pub fn unclassified(message: impl Into<String>) -> Self {
        Self::Unclassified {
            message: message.into(),
        }
    }

    /// What the host can offer for this failure.
    #[must_use]
    pub fn remedy(&self) -> Remedy {
        match self {
            Self::TransportClosed { .. } => Remedy::Retry,
            Self::AdapterInstall { kind, .. } => {
                if kind.retryable() {
                    Remedy::Retry
                } else {
                    Remedy::NoneAvailable
                }
            }
            Self::AuthRequired { .. } => Remedy::Reauthenticate,
            Self::Categorized { kind, .. } => kind.remedy(),
            Self::Runtime { kind, .. } => kind.remedy(),
            Self::Unclassified { .. } => Remedy::NoneAvailable,
            // Continuing is a new instruction to the agent, not a retry of the
            // same request; the chat offers it from the stop itself.
            Self::Stopped(_) => Remedy::NoneAvailable,
        }
    }

    /// Original diagnostic detail. Hosts localize the structured failure kind.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::TransportClosed { message }
            | Self::AdapterInstall { message, .. }
            | Self::AuthRequired { message }
            | Self::Categorized { message, .. }
            | Self::Runtime { message, .. }
            | Self::Unclassified { message } => message,
            // Log and report-detail wording; the transcript row is localized by
            // the chat's `failure_message`, as the wire-text variants are not.
            Self::Stopped(stop) => match stop {
                crate::stop_reason::EarlyStop::MaxTokens => {
                    "The answer was cut off at the model's output limit."
                }
                crate::stop_reason::EarlyStop::MaxTurnRequests => {
                    "The agent reached its request limit for this turn."
                }
                crate::stop_reason::EarlyStop::Refusal => "The model declined to continue.",
            },
        }
    }
}

impl std::fmt::Display for AcpFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

/// The ACP TypeScript SDK's message for a thrown error it wraps, whose own
/// message then travels only in `data.details`.
const BARE_INTERNAL_ERROR: &str = "Internal error";

/// Without `data.details` a wrapped error's cause, such as a missing native
/// CLI, never reaches the user or the log. An adapter that words its own
/// message already explains it, so only the bare message takes the details.
fn message_with_details(error: &AcpProtocolError) -> String {
    let details = error
        .data
        .as_ref()
        .and_then(|data| data.get("details"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|details| !details.is_empty() && *details != BARE_INTERNAL_ERROR);
    match details {
        Some(details) if error.message == BARE_INTERNAL_ERROR => {
            format!("{BARE_INTERNAL_ERROR}: {details}")
        }
        _ => error.message.clone(),
    }
}

/// Read `data.errorKind`, if the error carries one.
fn error_kind(error: &AcpProtocolError) -> Option<FailureKind> {
    let kind = error.data.as_ref()?.get("errorKind")?.as_str()?;
    Some(FailureKind::from_wire(kind))
}

#[cfg(test)]
mod tests;
