//! Host discovery: `Host` entries in `~/.ssh/config` (following `Include`) and `~/.ssh/known_hosts`.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Config,
    KnownHosts,
    /// The host is not in an ssh file. sx knows it from the `[hosts]` table of its own config: the
    /// user connected to it, or saved options for it.
    History,
    /// A plugin gave the host. The name is the name of the plugin.
    Plugin(String),
}

impl Source {
    /// Name shown in the host list.
    pub fn label(&self) -> &str {
        match self {
            Source::Config => "config",
            Source::KnownHosts => "known_hosts",
            Source::History => "history",
            Source::Plugin(name) => name,
        }
    }
}

/// What a plugin tells about a host, to search for it and to read about it. Nothing here goes to ssh.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostInfo {
    /// Words about the host, such as a role or a region. The host search matches them.
    pub tags: Vec<String>,
    /// Facts about the host, such as an instance id. The Hosts page shows them for the selected host.
    pub meta: std::collections::BTreeMap<String, String>,
    /// The profile that the plugin sets for the host. It is enforced: the choice of the user does not count.
    pub profile: Option<String>,
    /// The environment that the plugin sets for the host. It is enforced like the profile.
    pub env: Option<String>,
    /// The snippets that the plugin forces for the host. They are enforced like the profile.
    pub snippets: Vec<String>,
    /// The keep-alive interval in seconds that the plugin sets for the host. It goes to ssh, after the options of the user.
    pub keepalive: Option<u32>,
}

impl HostInfo {
    /// Whether the text is in a tag or in the value of a meta entry, ignoring case.
    pub fn contains(&self, text: &str) -> bool {
        let text = text.trim().to_lowercase();
        !text.is_empty() && self.tags.iter().chain(self.meta.values()).any(|t| t.to_lowercase().contains(&text))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEntry {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<String>,
    pub source: Source,
    /// ssh arguments that a plugin sets for the host. ssh does not know the alias of a plugin host,
    /// so these name the real one. They are empty for a host from `~/.ssh/config`.
    pub plugin_args: Vec<String>,
    pub info: HostInfo,
}

impl HostEntry {
    pub fn new(alias: &str, source: Source) -> Self {
        HostEntry { alias: alias.to_string(), hostname: None, user: None, port: None, source, plugin_args: Vec::new(), info: HostInfo::default() }
    }

    /// `user@hostname:port`, only the parts that are known.
    pub fn target(&self) -> String {
        self.target_with(None, None)
    }

    /// Like [`target`](Self::target), with a user and a port that replace the ones from the config.
    pub fn target_with(&self, user: Option<&str>, port: Option<&str>) -> String {
        let mut s = String::new();
        if let Some(u) = user.or(self.user.as_deref()) {
            s.push_str(u);
            s.push('@');
        }
        s.push_str(self.hostname.as_deref().unwrap_or(&self.alias));
        if let Some(p) = port.or(self.port.as_deref()) {
            s.push(':');
            s.push_str(p);
        }
        s
    }
}

fn is_pattern(s: &str) -> bool {
    s.contains(['*', '?', '!']) || s.is_empty()
}

fn split_keyword(line: &str) -> Option<(String, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let value = line[end..].trim_start_matches(|c: char| c.is_whitespace() || c == '=').trim();
    Some((line[..end].to_ascii_lowercase(), value))
}

/// Parses one ssh config file's text. `ssh_dir` resolves relative `Include` paths.
fn parse_config(text: &str, ssh_dir: &Path, depth: u8, out: &mut Vec<HostEntry>) {
    // Indices into `out` for the current `Host` block (a block can name several hosts).
    let mut block: Vec<usize> = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = split_keyword(line) else { continue };
        match key.as_str() {
            "host" => {
                block.clear();
                for pat in value.split_whitespace().map(|p| p.trim_matches('"')) {
                    if is_pattern(pat) {
                        continue;
                    }
                    if let Some(i) = out.iter().position(|h| h.alias == pat) {
                        block.push(i);
                    } else {
                        out.push(HostEntry::new(pat, Source::Config));
                        block.push(out.len() - 1);
                    }
                }
            }
            "match" => block.clear(),
            "hostname" | "user" | "port" => {
                for &i in &block {
                    let slot = match key.as_str() {
                        "hostname" => &mut out[i].hostname,
                        "user" => &mut out[i].user,
                        _ => &mut out[i].port,
                    };
                    slot.get_or_insert_with(|| value.to_string()); // ssh: first value wins
                }
            }
            "include" if depth < 4 => {
                for pat in value.split_whitespace() {
                    for path in expand_include(pat, ssh_dir) {
                        if let Ok(inc) = fs::read_to_string(&path) {
                            // Includes inside a Host block are rare; treat them as top level.
                            parse_config(&inc, ssh_dir, depth + 1, out);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn expand_include(pat: &str, ssh_dir: &Path) -> Vec<PathBuf> {
    let pat = pat.trim_matches('"');
    let full = if let Some(rest) = pat.strip_prefix("~/") {
        ssh_dir.parent().map_or_else(|| PathBuf::from(rest), |h| h.join(rest))
    } else if Path::new(pat).is_absolute() {
        PathBuf::from(pat)
    } else {
        ssh_dir.join(pat)
    };
    glob::glob(&full.to_string_lossy()).map(|paths| paths.flatten().collect()).unwrap_or_default()
}

/// Adds plain (unhashed) known_hosts names that are not already listed.
fn parse_known_hosts(text: &str, out: &mut Vec<HostEntry>) {
    for line in text.lines() {
        let first = line.split_whitespace().next().unwrap_or("");
        if first.is_empty() || first.starts_with(['#', '|', '@']) {
            continue;
        }
        for name in first.split(',') {
            let (host, port) = match name.strip_prefix('[').and_then(|r| r.split_once("]:")) {
                Some((h, p)) => (h, Some(p)),
                None => (name, None),
            };
            if is_pattern(host) || out.iter().any(|h| h.alias == host || h.hostname.as_deref() == Some(host)) {
                continue;
            }
            let mut entry = HostEntry::new(host, Source::KnownHosts);
            entry.port = port.map(String::from);
            out.push(entry);
        }
    }
}

/// Hosts from `<home>/.ssh/config` and `<home>/.ssh/known_hosts`. Missing files are fine.
pub fn load_hosts(home: &Path) -> Vec<HostEntry> {
    let ssh_dir = home.join(".ssh");
    let mut out = Vec::new();
    if let Ok(text) = fs::read_to_string(ssh_dir.join("config")) {
        parse_config(&text, &ssh_dir, 0, &mut out);
    }
    if let Ok(text) = fs::read_to_string(ssh_dir.join("known_hosts")) {
        parse_known_hosts(&text, &mut out);
    }
    out
}

#[cfg(test)]
mod tests;
