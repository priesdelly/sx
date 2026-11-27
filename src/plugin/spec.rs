//! How a plugin is saved in `config.toml`.

use serde::{Deserialize, Serialize};

/// The time a plugin gets to answer a request, when the user sets none.
pub const DEFAULT_TIMEOUT_MS: u64 = 5000;

/// One `[plugins.<name>]` table.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct PluginSpec {
    /// The program and its arguments. They are never given to a shell.
    #[serde(default)]
    pub command: Vec<String>,
    /// A plugin is off until the user turns it on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub enabled: bool,
    /// The capabilities that the user approved. sx ignores the rest of what the plugin offers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caps: Vec<String>,
    /// The hash of the content that the user approved, see [`super::trust::content_hash`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approved_hash: String,
    /// The name that the plugin gave in `hello` when the user approved it. A plugin that answers with
    /// another name needs a new approval.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approved_name: String,
    /// The time for one request, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Environment variables that the plugin may see besides the short list that it always gets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pass_env: Vec<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl PluginSpec {
    pub fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS).clamp(100, 120_000))
    }
}

/// Says why a name cannot be used for a plugin.
pub fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !name.starts_with(['-', '_']);
    if ok { Ok(()) } else { Err("a plugin name has 1 to 32 characters: a-z, 0-9, - and _, and it does not start with - or _".into()) }
}

/// Says why a command cannot be used for a plugin.
pub fn check_command(command: &[String]) -> Result<(), String> {
    match command.first() {
        None => Err("the command is empty".into()),
        Some(p) if p.trim().is_empty() => Err("the program name is empty".into()),
        _ if command.iter().any(|a| a.contains('\0') || a.contains('\n')) => Err("an argument has a newline or a null byte".into()),
        _ => Ok(()),
    }
}
