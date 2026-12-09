//! Seed a managed account with canonical MCP servers once.
//! Existing account configuration is authoritative and never overwritten.

use std::path::Path;

use serde_json::{Map, Value};

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;
use daruda_store::persistence::save_json_atomic;

/// Filename of the Claude Code config file that holds `mcpServers`
/// (User/Local scopes) and, for a managed account's isolated
/// `CLAUDE_CONFIG_DIR`, that account's `oauthAccount`. Mirrors
/// `app::agent::mcp::parse::CLAUDE_JSON_FILE` — kept as a local
/// constant so this GPUI-free crate doesn't depend on `app`.
const CLAUDE_JSON_FILE: &str = ".claude.json";

/// Top-level key shared across every account's config file.
const MCP_SERVERS_KEY: &str = "mcpServers";

/// Seed an absent account MCP map from the canonical config before launch.
/// Existing maps (including empty maps) and malformed account files are
/// preserved. This compatibility name remains for the two existing callers.
pub fn mirror_shared_mcp_servers(config_dir: &Path) {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    mirror_into(&home.join(CLAUDE_JSON_FILE), config_dir);
}

/// Seam for [`mirror_shared_mcp_servers`]: takes the canonical file's
/// path directly so tests don't depend on the real `$HOME`.
fn mirror_into(canonical_path: &Path, config_dir: &Path) {
    let canonical_raw = match std::fs::read_to_string(canonical_path) {
        Ok(raw) => raw,
        // Missing/unreadable canonical file — nothing to mirror, and
        // clobbering the account file's `mcpServers` on a read failure
        // would be worse than leaving it as-is.
        Err(_) => return,
    };
    let canonical_value: Value = match serde_json::from_str(&canonical_raw) {
        Ok(value) => value,
        Err(_) => return,
    };
    let mcp_servers = canonical_value
        .get(MCP_SERVERS_KEY)
        .cloned()
        // Absent key = shared state is "no servers", not "leave
        // whatever the account file already has".
        .unwrap_or_else(|| Value::Object(Map::new()));

    let account_path = config_dir.join(CLAUDE_JSON_FILE);
    let mut account_value: Value = match std::fs::read_to_string(&account_path) {
        Ok(raw) => match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => return,
        },
        // File genuinely absent — start fresh (nothing to preserve).
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Map::new()),
        // The file exists but couldn't be read (transient IO/permission
        // error): do NOT write a fresh object back — that would silently
        // discard the account's `oauthAccount` (login identity). Skip the
        // mirror this time; a later spawn retries.
        Err(_) => return,
    };
    let Some(map) = account_value.as_object_mut() else {
        return;
    };
    if map.contains_key(MCP_SERVERS_KEY) {
        return;
    }
    map.insert(MCP_SERVERS_KEY.to_string(), mcp_servers);

    if let Err(e) = save_json_atomic(config_dir, &account_path, &account_value) {
        LogWriter::log(
            ErrorReport::new("Failed to mirror shared MCP servers into account config")
                .from_error(&e)
                .severity(ErrorSeverity::Warning)
                .at(file!(), line!())
                .dedup("account.mcp.mirror_write_failed")
                .build(),
        );
    }
}

#[cfg(test)]
mod tests;
