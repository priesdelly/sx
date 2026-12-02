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
    /// The address of a plugin that is a WebSocket server. A plugin has a `command` or a `url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The token that sx sends to a plugin at a `url`, sealed with the key of this sx (see [`super::secret`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// A plugin is off until the user turns it on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub enabled: bool,
    /// The capabilities that the user approved. sx ignores the rest of what the plugin offers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caps: Vec<String>,
    /// The hash of the content that the user approved, see [`super::trust::content_hash`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approved_hash: String,
    /// The `url` that the user approved. A plugin whose `url` is another needs a new approval.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approved_url: String,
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
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
        && !name.starts_with(['-', '_', '.'])
        && !name.ends_with('.')
        && !name.contains("..");
    if ok { Ok(()) } else { Err("a plugin name has 1 to 64 characters: a-z, 0-9, -, _ and ., and it does not start with - _ or .".into()) }
}

/// Says why a name that a plugin gives in `hello` cannot be its name. The name is `namespace.name`:
/// the namespace says who made the plugin, so two authors do not clash.
pub fn check_plugin_id(name: &str) -> Result<(), String> {
    let part = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !p.starts_with('-');
    match name.split_once('.') {
        Some((namespace, short)) if part(namespace) && part(short) && name.len() <= 64 => Ok(()),
        _ => Err(format!(
            "the plugin calls itself \"{name}\", and a plugin name has the form namespace.name: a-z, 0-9 and - in each part, one dot between them"
        )),
    }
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

/// Says why a URL cannot be used for a plugin. Only `wss://` is allowed, and `ws://` only for the
/// machine of the user, because a plugin at another address gets the host list and its token in the clear.
pub fn check_url(url: &str) -> Result<(), String> {
    let uri: tungstenite::http::Uri = url.parse().map_err(|_| "the URL is not valid".to_string())?;
    let host = uri.host().unwrap_or("").trim_start_matches('[').trim_end_matches(']');
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("the URL has a space or a control character".into());
    }
    if host.is_empty() {
        return Err("the URL has no host".into());
    }
    if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
        return Err("the URL has a user name or a password: give the token as a token".into());
    }
    match uri.scheme_str() {
        Some("wss") => Ok(()),
        Some("ws") if matches!(host, "localhost" | "127.0.0.1" | "::1") => Ok(()),
        Some("ws") => Err("ws:// is for this machine only: use wss:// for another address".into()),
        _ => Err("the URL must start with wss:// (or ws:// for this machine)".into()),
    }
}

/// Says if a word is the address of a WebSocket plugin, so a command that is one word long can be told apart.
pub fn is_url(word: &str) -> bool {
    word.starts_with("ws://") || word.starts_with("wss://")
}
