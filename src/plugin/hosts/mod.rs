//! The host list and the plugins.
//!
//! sx builds the list from every source: `~/.ssh/config`, `~/.ssh/known_hosts` and the hosts that it
//! knows from its own config (the history). Each host keeps the name of its source. Then it asks each plugin that is
//! on, one after the other, in the order of `plugin_order`. A plugin gets the list as it is and
//! answers with the list it wants. It can add hosts, remove them, change them and put them in another
//! order. The next plugin gets what the one before made. A plugin can stop the chain.
//!
//! sx keeps no copy of the list. It runs the chain every time it needs the list, and a plugin that is
//! slow keeps its own cache. A request carries `fresh`, which tells the plugin to skip that cache.

use std::collections::{HashMap, HashSet};
use std::path::Path;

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
        && item.keepalive.is_none_or(|k| k <= MAX_KEEPALIVE)
        && item.profile.as_deref().is_none_or(|p| safe_word(p, "/"))
        && item.env.as_deref().is_none_or(|e| safe_word(e, "/"))
        && item.snippets.iter().all(|s| safe_word(s, "/"))
}

/// The longest keep-alive interval that sx takes, in seconds (one day).
pub const MAX_KEEPALIVE: u32 = 86_400;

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
        keepalive: e.info.keepalive,
        tags: e.info.tags.clone(),
        meta: e.info.meta.clone(),
        profile: e.info.profile.clone(),
        env: e.info.env.clone(),
        snippets: e.info.snippets.clone(),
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
pub fn fetch(spec: &PluginSpec, transport: &mut dyn Transport, input: &[HostItem], fresh: bool) -> Result<Fetched, String> {
    if !spec.enabled || !spec.caps.iter().any(|c| c == CAP) {
        return Err("the plugin is off, or you did not approve hosts".into());
    }
    sync(spec, transport, input, fresh, true)?.hosts.unwrap_or_else(|| Err("the plugin did not answer the sync request".into()))
}

/// What one `sync` answer gave. A part is `None` when the user did not approve it.
pub struct Synced {
    pub hosts: Option<Result<Fetched, String>>,
    pub content: Option<Result<super::content::Content, String>>,
}

/// Sends one `sync` request and reads both parts of the answer. The hosts count only with
/// `with_hosts`, and the snippets, profiles and environments only when the user approved them. An
/// `Err` means that the plugin gave no usable answer at all.
pub fn sync(spec: &PluginSpec, transport: &mut dyn Transport, input: &[HostItem], fresh: bool, with_hosts: bool) -> Result<Synced, String> {
    let with_hosts = with_hosts && spec.caps.iter().any(|c| c == CAP);
    let gives = super::content::gives_content(&spec.caps);
    if !spec.enabled || !(with_hosts || gives) {
        return Err("the plugin is off, or you did not approve anything".into());
    }
    let sent = if with_hosts { input.to_vec() } else { Vec::new() };
    let run = transport.exchange(&[Request::Sync { fresh, hosts: sent }], spec.timeout()).map_err(|e| e.to_string())?;
    let (hosts, stop, snippets, profiles, envs) = match run.replies.into_iter().next() {
        Some(Reply::Sync { hosts, stop, snippets, profiles, envs }) => (hosts, stop, snippets, profiles, envs),
        Some(Reply::Error { code, message }) => {
            return Err(format!("the plugin refused: {} ({message})", code.as_str()));
        }
        _ => return Err("the plugin did not answer the sync request".into()),
    };
    let hosts = with_hosts.then(|| {
        if !run.hello.caps.iter().any(|c| c == CAP) {
            return Err("the plugin does not offer hosts".to_string());
        }
        // A plugin that leaves `hosts` out keeps the list as it is.
        let hosts = hosts.unwrap_or_else(|| input.to_vec());
        if hosts.len() > MAX_HOSTS {
            return Err(format!("the plugin gave {} hosts, the most is {MAX_HOSTS}", hosts.len()));
        }
        let total = hosts.len();
        let mut seen = HashSet::new();
        let mut hosts: Vec<HostItem> = hosts.into_iter().filter(|h| valid(h) && seen.insert(h.alias.clone())).collect();
        hosts.iter_mut().for_each(clean_info);
        Ok(Fetched { dropped: total - hosts.len(), hosts, stop })
    });
    let content = gives.then(|| super::content::check(&run.hello.caps, &spec.caps, snippets, profiles, envs));
    Ok(Synced { hosts, content })
}

/// Says if the plugin sent back an item as sx sent it. The source field does not count.
fn same_as_sent(sent: &HostItem, back: &HostItem) -> bool {
    HostItem { source: None, ..sent.clone() } == HostItem { source: None, ..back.clone() }
}

/// Makes the list that a plugin wants.
///
/// - An item with an alias that is in the list is that host. A field that the item has replaces the
///   field of the host. A field that the item has not keeps its value. sx never reads the `source`
///   of an item. A host that only the history knew becomes a host of the plugin when the plugin
///   gives it with other fields than sx sent: a host from a plugin has priority over the history.
///   A history host that comes back as it was sent stays in the history.
/// - An item with a new alias is a new host. Its source is the plugin.
/// - A host that has no item is removed.
/// - The order is the order of the items.
pub fn interpret(current: &[HostEntry], items: &[HostItem], plugin: &str) -> Vec<HostEntry> {
    let by_alias: HashMap<&str, &HostEntry> = current.iter().map(|h| (h.alias.as_str(), h)).collect();
    items
        .iter()
        .map(|item| {
            let mut e = match by_alias.get(item.alias.as_str()) {
                Some(h) => {
                    let mut e = (*h).clone();
                    if e.source == Source::History && !same_as_sent(&to_item(&e), item) {
                        e.source = Source::Plugin(plugin.to_string());
                    }
                    e
                }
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
            e.info.keepalive = item.keepalive.or(e.info.keepalive);
            if !item.tags.is_empty() {
                e.info.tags.clone_from(&item.tags);
            }
            if !item.meta.is_empty() {
                e.info.meta.clone_from(&item.meta);
            }
            if item.profile.is_some() {
                e.info.profile.clone_from(&item.profile);
            }
            if item.env.is_some() {
                e.info.env.clone_from(&item.env);
            }
            // A plugin adds snippets of its own, and cannot take away what is there.
            let own = format!("{plugin}/");
            for s in item.snippets.iter().filter(|s| s.starts_with(&own)) {
                if !e.info.snippets.contains(s) {
                    e.info.snippets.push(s.clone());
                }
            }
            e
        })
        .collect()
}

/// The ssh arguments that make ssh reach the host as the plugin says. An alias that is not in
/// `~/.ssh/config` means nothing to ssh, so these name the real host. They hold only what differs from
/// `base`, the host as sx read it before the plugins.
fn plugin_args(e: &HostEntry, base: Option<&HostEntry>) -> Vec<String> {
    let new = |own: &Option<String>, was: fn(&HostEntry) -> &Option<String>| own.is_some() && base.is_none_or(|b| was(b) != own);
    let mut args = Vec::new();
    if let Some(h) = &e.hostname
        && new(&e.hostname, |b| &b.hostname)
    {
        args.extend(["-o".to_string(), format!("HostName={h}")]);
    }
    if let Some(u) = &e.user
        && new(&e.user, |b| &b.user)
    {
        args.extend(["-l".to_string(), u.clone()]);
    }
    if let Some(p) = &e.port
        && new(&e.port, |b| &b.port)
    {
        args.extend(["-p".to_string(), p.clone()]);
    }
    if let Some(k) = e.info.keepalive
        && base.is_none_or(|b| b.info.keepalive != e.info.keepalive)
    {
        args.extend(["-o".to_string(), format!("ServerAliveInterval={k}")]);
    }
    args
}

/// What one plugin gave in a refresh.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// The length of the list that it made.
    pub hosts: usize,
    /// The length of the list that it got.
    pub received: usize,
    /// Hosts of the list it made that were not in the list it got.
    pub added: usize,
    /// Hosts of the list it got that are not in the list it made.
    pub removed: usize,
    pub dropped: usize,
}

impl Info {
    /// What the plugin did to the list, for the user.
    pub fn text(&self) -> String {
        format!("got {} hosts and gave back {}: {} added, {} removed", self.received, self.hosts, self.added, self.removed)
    }
}

/// The result of a refresh.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Refreshed {
    /// For each plugin that was asked, in order.
    pub results: Vec<(String, Result<Info, String>)>,
    /// The plugin that ended the chain.
    pub stopped_by: Option<String>,
    /// What the plugins gave in snippets, profiles and environments, from the same answers.
    pub content: Vec<(String, Result<super::content::Found, String>)>,
    /// The list that the chain made. It is `None` when no chain ran.
    pub hosts: Option<Vec<HostEntry>>,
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
    fresh: bool,
    plugins: &[(String, PluginSpec)],
    base: &[HostEntry],
    make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>,
) -> (Vec<HostEntry>, Refreshed) {
    let mut current: Vec<HostEntry> = base.to_vec();
    let mut refreshed = Refreshed::default();
    for (name, spec) in plugins {
        // After a plugin ended the chain, the others are asked for their content only.
        let with_hosts = spec.caps.iter().any(|c| c == CAP) && refreshed.stopped_by.is_none();
        let gives = super::content::gives_content(&spec.caps);
        if !with_hosts && !gives {
            continue;
        }
        let mut transport = make(name, spec);
        let input: Vec<HostItem> = if with_hosts { current.iter().map(to_item).collect() } else { Vec::new() };
        let (hosts, content) = match sync(spec, transport.as_mut(), &input, fresh, with_hosts) {
            Ok(s) => (s.hosts, s.content),
            Err(e) => (with_hosts.then(|| Err(e.clone())), gives.then_some(Err(e))),
        };
        if let Some(content) = content {
            let result = content.map(|c| super::content::found(&c, spec)).map_err(|e| failure(e, transport.stderr()));
            refreshed.content.push((name.clone(), result));
        }
        match hosts {
            Some(Ok(got)) => {
                let before: HashSet<String> = current.iter().map(|h| h.alias.clone()).collect();
                let received = current.len();
                current = interpret(&current, &got.hosts, name);
                let after: HashSet<&str> = current.iter().map(|h| h.alias.as_str()).collect();
                let info = Info {
                    hosts: current.len(),
                    received,
                    added: current.iter().filter(|h| !before.contains(&h.alias)).count(),
                    removed: before.iter().filter(|a| !after.contains(a.as_str())).count(),
                    dropped: got.dropped,
                };
                refreshed.results.push((name.clone(), Ok(info)));
                if got.stop {
                    refreshed.stopped_by = Some(name.clone());
                }
            }
            Some(Err(e)) => refreshed.results.push((name.clone(), Err(failure(e, transport.stderr())))),
            None => {}
        }
    }
    let by_alias: HashMap<&str, &HostEntry> = base.iter().map(|h| (h.alias.as_str(), h)).collect();
    for e in &mut current {
        e.plugin_args = plugin_args(e, by_alias.get(e.alias.as_str()).copied());
    }
    (current, refreshed)
}

/// The plugins that are on and may give hosts, in order.
pub fn active(cfg: &Config) -> Vec<(String, PluginSpec)> {
    super::ordered(cfg)
        .into_iter()
        .filter(|(_, s)| s.enabled && s.caps.iter().any(|c| c == CAP))
        .map(|(n, s)| (n.to_string(), s.clone()))
        .collect()
}

/// The plugins that are asked at a refresh: the ones that are on and give hosts or content, in order.
pub fn asked(cfg: &Config) -> Vec<(String, PluginSpec)> {
    super::ordered(cfg)
        .into_iter()
        .filter(|(_, s)| s.enabled && (s.caps.iter().any(|c| c == CAP) || super::content::gives_content(&s.caps)))
        .map(|(n, s)| (n.to_string(), s.clone()))
        .collect()
}

/// The hosts from every source, before any plugin: the ssh files, then the hosts that only the config
/// of sx knows (the user connected to them, or saved options for them).
pub fn base_hosts(home: Option<&Path>, cfg: &Config) -> Vec<HostEntry> {
    let mut list = home.map(crate::ssh_config::load_hosts).unwrap_or_default();
    let known: HashSet<String> = list.iter().map(|h| h.alias.clone()).collect();
    list.extend(cfg.hosts.keys().filter(|k| !known.contains(*k)).map(|k| HostEntry::new(k, Source::History)));
    list
}

/// Asks the plugins `plugins` now and gives the host list that the chain made. The plugins keep their
/// own caches: `fresh` tells them to skip them. A plugin that fails changes nothing.
pub fn load_with(
    home: Option<&Path>,
    cfg: &Config,
    dir: &Path,
    fresh: bool,
    plugins: &[(String, PluginSpec)],
    make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>,
) -> (Vec<HostEntry>, Refreshed) {
    let base = base_hosts(home, cfg);
    if plugins.is_empty() {
        // The content of a plugin that is off is gone.
        super::content::mark_changed(cfg, dir, &[]);
        return (base, Refreshed::default());
    }
    let (list, mut refreshed) = run_chain_with(fresh, plugins, &base, make);
    super::content::mark_changed(cfg, dir, &refreshed.content);
    refreshed.hosts = Some(list.clone());
    (list, refreshed)
}

/// A refresh: asks every plugin that gives hosts or content. The TUI and `sx plugin refresh` use it.
pub fn refresh(home: Option<&Path>, cfg: &Config, dir: &Path, fresh: bool) -> (Vec<HostEntry>, Refreshed) {
    load_with(home, cfg, dir, fresh, &asked(cfg), &mut |name, spec| super::transport_for(name, spec, dir))
}

/// The host list: every source, changed by the plugins that give hosts. It asks them every time.
pub fn load_with_plugins(home: Option<&Path>, cfg: &Config, dir: &Path) -> Vec<HostEntry> {
    load_with(home, cfg, dir, false, &active(cfg), &mut |name, spec| super::transport_for(name, spec, dir)).0
}

#[cfg(test)]
mod tests;
