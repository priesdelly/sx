//! The host list and the plugins.
//!
//! sx reads the hosts from `~/.ssh/config` and `~/.ssh/known_hosts`. Then it asks each plugin that is
//! on, one after the other, in the order of `plugin_order`. A plugin gets the list as it is and
//! answers with the list it wants. It can add hosts, remove them, change them and put them in another
//! order. The next plugin gets what the one before made. A plugin can stop the chain.
//!
//! sx saves what the chain changed (the hosts that were added, changed and removed) in
//! `<config dir>/plugins/hosts.json`. The TUI and the command line read that file, so they do not wait
//! for a plugin. A refresh runs the chain again and replaces the file.

use std::collections::{HashMap, HashSet};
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
}

/// The most tags of one host, and the longest tag, key and value. The Hosts page shows them, so they
/// stay short.
pub const MAX_TAGS: usize = 20;
pub const MAX_TAG: usize = 32;
pub const MAX_META: usize = 20;
pub const MAX_KEY: usize = 32;
pub const MAX_VALUE: usize = 200;

/// Text that is safe to show in the terminal: no control character, no space at the ends, and not
/// longer than `max` characters.
fn clean_text(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

/// Makes the tags and the meta of an item short and plain. An empty tag or key is dropped, and so is a
/// tag that comes twice. What is more than the limit is dropped.
pub fn clean_info(item: &mut HostItem) {
    let mut tags: Vec<String> = Vec::new();
    for t in item.tags.iter().map(|t| clean_text(t, MAX_TAG)) {
        if !t.is_empty() && !tags.contains(&t) {
            tags.push(t);
        }
    }
    tags.truncate(MAX_TAGS);
    item.tags = tags;
    let meta = std::mem::take(&mut item.meta);
    for (k, v) in meta {
        let (k, v) = (clean_text(&k, MAX_KEY), clean_text(&v, MAX_VALUE));
        if !k.is_empty() && item.meta.len() < MAX_META {
            item.meta.entry(k).or_insert(v);
        }
    }
}

/// What sx sends to a plugin for one host.
pub fn to_item(e: &HostEntry) -> HostItem {
    HostItem {
        alias: e.alias.clone(),
        hostname: e.hostname.clone(),
        user: e.user.clone(),
        port: e.port.as_deref().and_then(|p| p.parse().ok()),
        tags: e.info.tags.clone(),
        meta: e.info.meta.clone(),
        source: Some(e.source.label().to_string()),
    }
}

/// What a plugin answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub hosts: Vec<HostItem>,
    /// How many items sx left out because they were not valid, or came twice.
    pub dropped: usize,
    /// The plugin ended the chain.
    pub stop: bool,
}

/// Sends the list to the plugin and reads the list it wants.
pub fn fetch(spec: &PluginSpec, transport: &mut dyn Transport, input: &[HostItem]) -> Result<Fetched, String> {
    if !spec.enabled || !spec.caps.iter().any(|c| c == CAP) {
        return Err("the plugin is off, or you did not approve hosts".into());
    }
    let request = Request::Hosts { hosts: input.to_vec() };
    let run = transport.exchange(&[request], spec.timeout()).map_err(|e| e.to_string())?;
    if !run.hello.caps.iter().any(|c| c == CAP) {
        return Err("the plugin does not offer hosts".into());
    }
    match run.replies.into_iter().next() {
        Some(Reply::Hosts { hosts, stop }) => {
            if hosts.len() > MAX_HOSTS {
                return Err(format!("the plugin gave {} hosts, the most is {MAX_HOSTS}", hosts.len()));
            }
            let total = hosts.len();
            let mut seen = HashSet::new();
            let mut hosts: Vec<HostItem> = hosts.into_iter().filter(|h| valid(h) && seen.insert(h.alias.clone())).collect();
            hosts.iter_mut().for_each(clean_info);
            Ok(Fetched { dropped: total - hosts.len(), hosts, stop })
        }
        Some(Reply::Error { code, message }) => Err(format!("the plugin refused: {} ({message})", code.as_str())),
        _ => Err("the plugin did not answer the hosts request".into()),
    }
}

/// Makes the list that a plugin wants.
///
/// - An item with an alias that is in the list is that host. A field that the item has replaces the
///   field of the host. A field that the item has not keeps its value.
/// - An item with a new alias is a new host. Its source is the plugin.
/// - A host that has no item is removed.
/// - The order is the order of the items.
pub fn interpret(current: &[HostEntry], items: &[HostItem], plugin: &str) -> Vec<HostEntry> {
    let by_alias: HashMap<&str, &HostEntry> = current.iter().map(|h| (h.alias.as_str(), h)).collect();
    items
        .iter()
        .map(|item| {
            let mut e = match by_alias.get(item.alias.as_str()) {
                Some(h) => (*h).clone(),
                None => HostEntry {
                    alias: item.alias.clone(),
                    hostname: None,
                    user: None,
                    port: None,
                    source: Source::Plugin(plugin.to_string()),
                    plugin_args: Vec::new(),
                    info: Default::default(),
                },
            };
            e.hostname = item.hostname.clone().or(e.hostname);
            e.user = item.user.clone().or(e.user);
            e.port = item.port.map(|p| p.to_string()).or(e.port);
            if !item.tags.is_empty() {
                e.info.tags.clone_from(&item.tags);
            }
            if !item.meta.is_empty() {
                e.info.meta.clone_from(&item.meta);
            }
            e
        })
        .collect()
}

/// A host that a plugin added.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Added {
    pub plugin: String,
    #[serde(flatten)]
    pub item: HostItem,
}

/// What the plugins changed in the list that sx read from the ssh files.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Delta {
    #[serde(default)]
    pub added: Vec<Added>,
    /// Hosts that exist. Each item has the alias and only the fields that changed.
    #[serde(default)]
    pub changed: Vec<HostItem>,
    #[serde(default)]
    pub removed: Vec<String>,
    /// The plugin that ended the chain at the last refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<String>,
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// What differs between the list that sx read and the list that the plugins made.
pub fn diff(base: &[HostEntry], made: &[HostEntry]) -> Delta {
    let by_alias: HashMap<&str, &HostEntry> = base.iter().map(|h| (h.alias.as_str(), h)).collect();
    let kept: HashSet<&str> = made.iter().map(|h| h.alias.as_str()).collect();
    let mut delta = Delta::default();
    for e in made {
        match by_alias.get(e.alias.as_str()) {
            None => {
                let mut item = to_item(e);
                item.source = None;
                delta.added.push(Added { plugin: e.source.label().to_string(), item });
            }
            Some(b) => {
                let mut c = HostItem { alias: e.alias.clone(), ..HostItem::default() };
                if e.hostname != b.hostname {
                    c.hostname.clone_from(&e.hostname);
                }
                if e.user != b.user {
                    c.user.clone_from(&e.user);
                }
                if e.port != b.port {
                    c.port = e.port.as_deref().and_then(|p| p.parse().ok());
                }
                if e.info.tags != b.info.tags {
                    c.tags.clone_from(&e.info.tags);
                }
                if e.info.meta != b.info.meta {
                    c.meta.clone_from(&e.info.meta);
                }
                if c.hostname.is_some() || c.user.is_some() || c.port.is_some() || !c.tags.is_empty() || !c.meta.is_empty() {
                    delta.changed.push(c);
                }
            }
        }
    }
    delta.removed = base.iter().filter(|h| !kept.contains(h.alias.as_str())).map(|h| h.alias.clone()).collect();
    delta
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

/// Puts what the plugins changed in a list that was read from the ssh files. A host that the plugins
/// removed stays out. A change to a host that is not in the list any more is ignored. A host that
/// a plugin added and the list has now is left as it is.
pub fn apply(mut list: Vec<HostEntry>, delta: &Delta) -> Vec<HostEntry> {
    if delta.is_empty() {
        return list;
    }
    let removed: HashSet<&str> = delta.removed.iter().map(String::as_str).collect();
    list.retain(|h| !removed.contains(h.alias.as_str()));
    let at: HashMap<String, usize> = list.iter().enumerate().map(|(i, h)| (h.alias.clone(), i)).collect();
    for c in &delta.changed {
        if let Some(&i) = at.get(&c.alias) {
            let h = &mut list[i];
            h.hostname = c.hostname.clone().or(h.hostname.take());
            h.user = c.user.clone().or(h.user.take());
            h.port = c.port.map(|p| p.to_string()).or(h.port.take());
            h.plugin_args = ssh_args(c);
            if !c.tags.is_empty() {
                h.info.tags.clone_from(&c.tags);
            }
            if !c.meta.is_empty() {
                h.info.meta.clone_from(&c.meta);
            }
        }
    }
    for a in &delta.added {
        if !at.contains_key(&a.item.alias) {
            list.push(HostEntry {
                alias: a.item.alias.clone(),
                hostname: a.item.hostname.clone(),
                user: a.item.user.clone(),
                port: a.item.port.map(|p| p.to_string()),
                source: Source::Plugin(a.plugin.clone()),
                plugin_args: ssh_args(&a.item),
                info: crate::ssh_config::HostInfo { tags: a.item.tags.clone(), meta: a.item.meta.clone() },
            });
        }
    }
    list
}

/// What one plugin gave in a refresh.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// The length of the list that it made.
    pub hosts: usize,
    pub dropped: usize,
}

/// The result of a refresh.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Refreshed {
    /// For each plugin that was asked, in order.
    pub results: Vec<(String, Result<Info, String>)>,
    /// The plugin that ended the chain.
    pub stopped_by: Option<String>,
}

impl Refreshed {
    pub fn all_ok(&self) -> bool {
        self.results.iter().all(|(_, r)| r.is_ok())
    }
}

/// The reason of a failure, with the first line of stderr when the plugin wrote one.
fn failure(reason: String, stderr: &str) -> String {
    match stderr.lines().map(str::trim).find(|l| !l.is_empty()) {
        Some(line) => format!("{reason} (stderr: {})", line.chars().take(200).collect::<String>()),
        None => reason,
    }
}

/// Runs the chain on `base`. A plugin that fails is skipped: the list goes on as it was.
pub fn run_chain_with(
    plugins: &[(String, PluginSpec)],
    base: &[HostEntry],
    make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>,
) -> (Delta, Refreshed) {
    let mut current: Vec<HostEntry> = base.to_vec();
    let mut refreshed = Refreshed::default();
    for (name, spec) in plugins {
        let mut transport = make(name, spec);
        let input: Vec<HostItem> = current.iter().map(to_item).collect();
        match fetch(spec, transport.as_mut(), &input) {
            Ok(got) => {
                current = interpret(&current, &got.hosts, name);
                refreshed.results.push((name.clone(), Ok(Info { hosts: current.len(), dropped: got.dropped })));
                if got.stop {
                    refreshed.stopped_by = Some(name.clone());
                    break;
                }
            }
            Err(e) => refreshed.results.push((name.clone(), Err(failure(e, transport.stderr())))),
        }
    }
    let mut delta = diff(base, &current);
    delta.stopped_by.clone_from(&refreshed.stopped_by);
    (delta, refreshed)
}

/// The plugins that are on and may give hosts, in order.
pub fn active(cfg: &Config) -> Vec<(String, PluginSpec)> {
    super::ordered(cfg)
        .into_iter()
        .filter(|(_, s)| s.enabled && s.caps.iter().any(|c| c == CAP))
        .map(|(n, s)| (n.to_string(), s.clone()))
        .collect()
}

pub fn cache_path(dir: &Path) -> PathBuf {
    dir.join("plugins").join("hosts.json")
}

pub fn save_delta(dir: &Path, delta: &Delta) -> io::Result<()> {
    fs::create_dir_all(dir.join("plugins"))?;
    let text = serde_json::to_string(delta).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    crate::config::write_atomic(&cache_path(dir), text.as_bytes())
}

/// What the plugins changed at the last refresh. A missing or damaged file is no change, and an item
/// that is not valid is left out.
pub fn load_delta(dir: &Path) -> Delta {
    let Ok(text) = fs::read_to_string(cache_path(dir)) else { return Delta::default() };
    let mut d: Delta = serde_json::from_str(&text).unwrap_or_default();
    d.added.retain(|a| valid(&a.item));
    d.added.truncate(MAX_HOSTS);
    d.changed.retain(valid);
    d.added.iter_mut().for_each(|a| clean_info(&mut a.item));
    d.changed.iter_mut().for_each(clean_info);
    d.removed.truncate(MAX_HOSTS);
    d
}

/// Forgets what the plugins changed.
pub fn forget(dir: &Path) {
    let _ = fs::remove_file(cache_path(dir));
}

/// Runs the chain with the plugins of the config and saves the result. When a plugin fails, the file
/// is left as it was: a list made without that plugin would lose its hosts.
pub fn refresh(cfg: &Config, dir: &Path, base: &[HostEntry]) -> Refreshed {
    refresh_with(cfg, dir, base, &mut |name, spec| Box::new(super::transport_for(name, spec, dir)))
}

pub fn refresh_with(
    cfg: &Config,
    dir: &Path,
    base: &[HostEntry],
    make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>,
) -> Refreshed {
    let (delta, mut refreshed) = run_chain_with(&active(cfg), base, make);
    if refreshed.all_ok()
        && let Err(e) = save_delta(dir, &delta)
    {
        refreshed.results.push(("sx".to_string(), Err(format!("cannot save the hosts: {e}"))));
    }
    refreshed
}

/// The host list: the ssh files, with what the plugins changed at the last refresh.
pub fn load_with_plugins(home: Option<&Path>, cfg: &Config, dir: &Path) -> Vec<HostEntry> {
    let base = home.map(crate::ssh_config::load_hosts).unwrap_or_default();
    if active(cfg).is_empty() {
        return base;
    }
    apply(base, &load_delta(dir))
}

#[cfg(test)]
mod tests;
