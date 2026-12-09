//! Reads a managed Codex account's identity from `<CODEX_HOME>/auth.json`.
//! Credentials live in that plaintext file (no Keychain), and the identity
//! sits in the `tokens.id_token` JWT payload. Best-effort: any failure
//! yields an empty identity.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

use crate::accounts::identity::AccountIdentity;

/// Plaintext credential file codex writes inside its `CODEX_HOME`.
const AUTH_FILE: &str = "auth.json";

/// Namespaced OIDC claim carrying the ChatGPT account + organization data.
const OPENAI_AUTH_CLAIM: &str = "https://api.openai.com/auth";

pub fn read_codex_identity(config_dir: &Path) -> AccountIdentity {
    read_id_token_claims(config_dir)
        .as_ref()
        .map(identity_from_claims)
        .unwrap_or_default()
}

/// `true` when `auth.json` parses into decodable identity claims.
pub fn has_codex_credentials(config_dir: &Path) -> bool {
    read_id_token_claims(config_dir).is_some()
}

fn read_id_token_claims(config_dir: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(config_dir.join(AUTH_FILE)).ok()?;
    let auth: Value = serde_json::from_str(&raw).ok()?;
    decode_jwt_payload(auth["tokens"]["id_token"].as_str()?)
}

/// Decode a JWT's payload segment. The signature is deliberately not
/// verified: this reads identity out of a local file the user already owns,
/// it is not an authorization decision.
fn decode_jwt_payload(token: &str) -> Option<Value> {
    let mut segments = token.split('.');
    let (_header, payload) = (segments.next()?, segments.next()?);
    segments.next()?;
    if segments.next().is_some() {
        return None;
    }
    // JWT segments are unpadded base64url; tolerate a padding producer.
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn identity_from_claims(claims: &Value) -> AccountIdentity {
    AccountIdentity {
        email: claims["email"].as_str().map(str::to_string),
        organization: default_organization_title(&claims[OPENAI_AUTH_CLAIM]["organizations"]),
    }
}

/// Title of the `is_default` organization, falling back to the first entry.
fn default_organization_title(organizations: &Value) -> Option<String> {
    let orgs = organizations.as_array()?;
    orgs.iter()
        .find(|org| org["is_default"].as_bool() == Some(true))
        .or_else(|| orgs.first())
        .and_then(|org| org["title"].as_str())
        .map(str::to_string)
}

#[cfg(test)]
mod tests;
