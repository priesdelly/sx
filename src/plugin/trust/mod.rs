//! What the user approved for a plugin, and how sx notices that it changed.
//!
//! A plugin is off until the user turns it on. The user then approves two things: the
//! capabilities (what the plugin may do) and a hash of the content that goes to a server (snippets,
//! profile and env data). sx computes the hash itself and never takes one from a plugin. When the
//! content changes, the hash differs and the plugin needs a new approval.

use sha2::{Digest, Sha256};

use super::spec::PluginSpec;

/// A part of the content that goes to a server.
pub struct Item<'a> {
    /// What it is, for example `snippet`, `profile` or `env`.
    pub kind: &'a str,
    pub name: &'a str,
    pub content: &'a str,
}

/// `sha256:` and the hex hash of the items. The order of the items does not matter. Each field has a
/// length in front of it, so that moving text from one field to the next gives another hash.
pub fn content_hash(items: &[Item<'_>]) -> String {
    let mut sorted: Vec<&Item<'_>> = items.iter().collect();
    sorted.sort_by(|a, b| (a.kind, a.name, a.content).cmp(&(b.kind, b.name, b.content)));
    let mut hasher = Sha256::new();
    for item in sorted {
        for field in [item.kind, item.name, item.content] {
            hasher.update((field.len() as u64).to_le_bytes());
            hasher.update(field.as_bytes());
        }
    }
    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

/// The capabilities that a plugin may use: what it offers and the user approved.
pub fn allowed_caps(spec: &PluginSpec, offered: &[String]) -> Vec<String> {
    offered.iter().filter(|c| spec.caps.contains(c)).cloned().collect()
}

/// The capabilities that need the user to look at them: offered, but not approved.
pub fn new_caps(spec: &PluginSpec, offered: &[String]) -> Vec<String> {
    offered.iter().filter(|c| !spec.caps.contains(c)).cloned().collect()
}

/// The state of the approval of a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// The user did not turn it on.
    Off,
    /// It is on, and the content is what the user approved.
    Approved,
    /// It is on, but the content is not what the user approved. The old content stays in use.
    Changed,
}

pub fn approval(spec: &PluginSpec, current_hash: &str) -> Approval {
    if !spec.enabled {
        Approval::Off
    } else if spec.approved_hash == current_hash {
        Approval::Approved
    } else {
        Approval::Changed
    }
}

#[cfg(test)]
mod tests;
