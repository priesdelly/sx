//! Hosts that plugins give: ask for them, keep the last answer, and merge them into the host list.
//!
//! The answer of a plugin is saved in `<config dir>/plugins/<name>/hosts.json`. The TUI and the
//! command line read that file, so they do not wait for a plugin. A refresh asks the plugins again
//! and replaces the file, but only when the plugin answered well.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::proto::{HostItem, Reply, Request};
use super::spec::PluginSpec;
use super::transport::Transport;
use crate::config::Config;
use crate::ssh_config::{HostEntry, Source};

/// The most hosts that sx takes from one plugin.
pub const MAX_HOSTS: usize = 10_000;

/// The capability name.
pub const CAP: &str = "hosts";

/// The hosts of one plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginHosts {
    pub plugin: String,
    pub hosts: Vec<HostItem>,
}

/// What a plugin gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub hosts: Vec<HostItem>,
    /// How many items sx left out because they were not valid.
    pub dropped: usize,
}

/// A word that is safe to give to ssh: it is not empty, has no space or control character, and does
/// not start with `-`, which ssh would read as an option.
fn safe_word(s: &str, extra: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('-')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') || extra.contains(c))
}

/// Says if sx takes this item. An alias goes to ssh as the host, so it must not look like an option.
pub fn valid(item: &HostItem) -> bool {
    safe_word(&item.alias, "@:%+")
        && item.hostname.as_deref().is_none_or(|h| safe_word(h, ":%[]"))
        && item.user.as_deref().is_none_or(|u| safe_word(u, "+"))
        && item.port.is_none_or(|p| p > 0)
        && item.id.as_deref().is_none_or(|i| !i.is_empty() && i.len() <= 255 && !i.contains(char::is_control))
}

/// Asks the plugin for its hosts.
pub fn fetch(spec: &PluginSpec, transport: &mut dyn Transport) -> Result<Fetched, String> {
    if !spec.enabled || !spec.caps.iter().any(|c| c == CAP) {
        return Err("the plugin is off, or you did not approve hosts".into());
    }
    let run = transport.exchange(&[Request::Hosts {}], spec.timeout()).map_err(|e| e.to_string())?;
    if !run.hello.caps.iter().any(|c| c == CAP) {
        return Err("the plugin does not offer hosts".into());
    }
    match run.replies.into_iter().next() {
        Some(Reply::Hosts { hosts }) => {
            if hosts.len() > MAX_HOSTS {
                return Err(format!("the plugin gave {} hosts, the most is {MAX_HOSTS}", hosts.len()));
            }
            let total = hosts.len();
            let hosts: Vec<HostItem> = hosts.into_iter().filter(valid).collect();
            Ok(Fetched { dropped: total - hosts.len(), hosts })
        }
        Some(Reply::Error { code, message }) => Err(format!("the plugin refused: {} ({message})", code.as_str())),
        _ => Err("the plugin did not answer the hosts request".into()),
    }
}

#[derive(Serialize, Deserialize)]
struct Cache {
    hosts: Vec<HostItem>,
}

pub fn cache_dir(dir: &Path, name: &str) -> PathBuf {
    dir.join("plugins").join(name)
}

pub fn save_cache(dir: &Path, name: &str, hosts: &[HostItem]) -> io::Result<()> {
    let folder = cache_dir(dir, name);
    fs::create_dir_all(&folder)?;
    let text = serde_json::to_string(&Cache { hosts: hosts.to_vec() }).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    crate::config::write_atomic(&folder.join("hosts.json"), text.as_bytes())
}

/// What the plugin gave last time. A missing or damaged file is an empty list.
pub fn load_cache(dir: &Path, name: &str) -> Vec<HostItem> {
    let Ok(text) = fs::read_to_string(cache_dir(dir, name).join("hosts.json")) else { return Vec::new() };
    let hosts = serde_json::from_str::<Cache>(&text).map(|c| c.hosts).unwrap_or_default();
    hosts.into_iter().filter(valid).take(MAX_HOSTS).collect()
}

/// Forgets what a plugin gave.
pub fn forget(dir: &Path, name: &str) {
    let _ = fs::remove_dir_all(cache_dir(dir, name));
}

/// The saved hosts of the plugins that are on and may give hosts, in the order of the config.
pub fn cached(cfg: &Config, dir: &Path) -> Vec<PluginHosts> {
    cfg.plugins
        .iter()
        .filter(|(_, s)| s.enabled && s.caps.iter().any(|c| c == CAP))
        .map(|(name, _)| PluginHosts { plugin: name.clone(), hosts: load_cache(dir, name) })
        .filter(|p| !p.hosts.is_empty())
        .collect()
}

/// Asks one plugin and saves the answer. Gives the number of hosts.
pub fn refresh(dir: &Path, name: &str, spec: &PluginSpec, transport: &mut dyn Transport) -> Result<Fetched, String> {
    let got = fetch(spec, transport)?;
    save_cache(dir, name, &got.hosts).map_err(|e| format!("cannot save the hosts: {e}"))?;
    Ok(got)
}

/// The result of a refresh for each plugin that was asked.
pub type Refreshed = Vec<(String, Result<Fetched, String>)>;

/// Asks every plugin that is on and may give hosts. Gives the result of each.
pub fn refresh_all(cfg: &Config, dir: &Path) -> Refreshed {
    cfg.plugins
        .iter()
        .filter(|(_, s)| s.enabled && s.caps.iter().any(|c| c == CAP))
        .map(|(name, spec)| {
            let mut transport = super::transport_for(name, spec, dir);
            (name.clone(), refresh(dir, name, spec, &mut transport))
        })
        .collect()
}

/// The ssh arguments that make ssh reach the host as the plugin says. An alias that is not in
/// `~/.ssh/config` means nothing to ssh, so these name the real host.
fn ssh_args(item: &HostItem) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(h) = &item.hostname {
        args.extend(["-o".to_string(), format!("HostName={h}")]);
    }
    if let Some(u) = &item.user {
        args.extend(["-l".to_string(), u.clone()]);
    }
    if let Some(p) = item.port {
        args.extend(["-p".to_string(), p.to_string()]);
    }
    args
}

/// Puts the hosts of the plugins in the list.
///
/// - A host with a new alias is added, and its source is the plugin.
/// - A host whose alias exists already is left alone, so `~/.ssh/config` wins.
/// - An item with `patch` changes the host that has its alias: only the fields it has.
/// - An item with `hidden` takes the host out of the list.
pub fn merge(mut list: Vec<HostEntry>, plugins: &[PluginHosts]) -> Vec<HostEntry> {
    let mut hidden: Vec<&str> = Vec::new();
    for p in plugins {
        for item in &p.hosts {
            let at = list.iter().position(|h| h.alias == item.alias);
            if item.patch {
                let Some(i) = at else { continue };
                if item.hidden {
                    hidden.push(&item.alias);
                    continue;
                }
                let h = &mut list[i];
                h.hostname = item.hostname.clone().or(h.hostname.take());
                h.user = item.user.clone().or(h.user.take());
                h.port = item.port.map(|p| p.to_string()).or(h.port.take());
                // The newest patch goes first, and ssh keeps the first value.
                let mut args = ssh_args(item);
                args.append(&mut h.plugin_args);
                h.plugin_args = args;
            } else if at.is_none() && !item.hidden {
                list.push(HostEntry {
                    alias: item.alias.clone(),
                    hostname: item.hostname.clone(),
                    user: item.user.clone(),
                    port: item.port.map(|p| p.to_string()),
                    source: Source::Plugin(p.plugin.clone()),
                    plugin_args: ssh_args(item),
                });
            }
        }
    }
    list.retain(|h| !hidden.contains(&h.alias.as_str()));
    list
}

/// The host list with the saved hosts of the plugins.
pub fn load_with_plugins(home: Option<&Path>, cfg: &Config, dir: &Path) -> Vec<HostEntry> {
    let base = home.map(crate::ssh_config::load_hosts).unwrap_or_default();
    merge(base, &cached(cfg, dir))
}
