//! The content that plugins give and the user approved.
//!
//! That is snippets, profiles and environments. They are read-only, and they go to the server like those of the
//! user. Their names are `<plugin>/<name>`, so they never clash with the names of the user. sx keeps
//! the approved content in `plugins/content.json` in the config directory. It never writes it to
//! `snippets/` or to `config.toml`.
//!
//! The user approves the content when they enable the plugin. sx asks the plugin again at a refresh.
//! If the content is not the one that the user approved, sx keeps the approved content and marks the
//! plugin as changed, until the user approves again.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::proto::{EnvItem, ProfileItem, Reply, Request, SnippetItem};
use super::spec::{PluginSpec, check_name};
use super::transport::Transport;
use super::trust::{self, Item};
use crate::config::{Config, write_atomic};

pub const CAP: &str = "snippets";
pub const PROFILES_CAP: &str = "profiles";
pub const ENVS_CAP: &str = "envs";

/// Whether any of the capabilities gives content.
pub fn gives_content(caps: &[String]) -> bool {
    caps.iter().any(|c| c == CAP || c == PROFILES_CAP || c == ENVS_CAP)
}

/// The most profiles that one plugin may have, and the most names in one of them.
pub const MAX_PROFILES: usize = 100;
pub const MAX_NAMES: usize = 200;

/// The most environments that one plugin may have, and the longest pattern, label or color.
pub const MAX_ENVS: usize = 100;
pub const MAX_TEXT: usize = 200;

/// The most snippets that one plugin may have.
pub const MAX_SNIPPETS: usize = 500;

/// The most text, in bytes, that one plugin may send. All the text goes to the server, and the whole
/// rc is small.
pub const MAX_BYTES: usize = 8 * 1024;

/// What one plugin gives. The user approves all of it with one hash.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Content {
    #[serde(default)]
    pub snippets: Vec<SnippetItem>,
    #[serde(default)]
    pub profiles: Vec<ProfileItem>,
    #[serde(default)]
    pub envs: Vec<EnvItem>,
}

impl Content {
    pub fn is_empty(&self) -> bool {
        self.snippets.is_empty() && self.profiles.is_empty() && self.envs.is_empty()
    }
}

/// The content that the user approved for one plugin.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Entry {
    #[serde(flatten)]
    pub content: Content,
    /// The plugin gave other content at the last refresh. The content in the entry stays in use.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changed: bool,
}

pub type Cache = BTreeMap<String, Entry>;

fn cache_path(dir: &Path) -> PathBuf {
    dir.join("plugins").join("content.json")
}

/// The hash of the content, as the approval stores it.
pub fn hash(content: &Content) -> String {
    let profiles: Vec<String> = content.profiles.iter().map(|p| serde_json::to_string(p).expect("a profile is always JSON")).collect();
    let mut all: Vec<Item<'_>> = content.snippets.iter().map(|s| Item { kind: "snippet", name: &s.name, content: &s.content }).collect();
    all.extend(content.profiles.iter().zip(&profiles).map(|(p, json)| Item { kind: "profile", name: &p.name, content: json }));
    let envs: Vec<String> = content.envs.iter().map(|e| serde_json::to_string(e).expect("an environment is always JSON")).collect();
    all.extend(content.envs.iter().zip(&envs).map(|(e, json)| Item { kind: "env", name: &e.name, content: json }));
    trust::content_hash(&all)
}

/// The bytes of text in the snippets.
pub fn size(items: &[SnippetItem]) -> usize {
    items.iter().map(|s| s.content.len()).sum()
}

/// Asks the plugin for what it gives in `caps`. The plugin gets no approval check here, because the
/// user needs the content to decide.
pub fn fetch(spec: &PluginSpec, transport: &mut dyn Transport, caps: &[String], fresh: bool) -> Result<Content, String> {
    let run = transport.exchange(&[Request::Sync { fresh, hosts: Vec::new() }], spec.timeout()).map_err(|e| e.to_string())?;
    match run.replies.into_iter().next() {
        Some(Reply::Sync { snippets, profiles, envs, .. }) => check(&run.hello.caps, caps, snippets, profiles, envs),
        Some(Reply::Error { code, message }) => Err(format!("the plugin refused: {} ({message})", code.as_str())),
        _ => Err("the plugin did not answer the sync request".into()),
    }
}

/// Takes the parts of a `sync` reply that the user approved (`caps`), and checks them. `offered` is
/// what the plugin said in its hello.
pub fn check(
    offered: &[String],
    caps: &[String],
    snippets: Option<Vec<SnippetItem>>,
    profiles: Option<Vec<ProfileItem>>,
    envs: Option<Vec<EnvItem>>,
) -> Result<Content, String> {
    let offers = |cap: &str| offered.iter().any(|c| c == cap);
    let wants = |cap: &str| caps.iter().any(|c| c == cap);
    for (cap, what) in [(CAP, "snippets"), (PROFILES_CAP, "profiles"), (ENVS_CAP, "envs")] {
        if wants(cap) && !offers(cap) {
            return Err(format!("the plugin does not offer {what}"));
        }
    }
    let snippets = if wants(CAP) { check_snippets(snippets.unwrap_or_default())? } else { Vec::new() };
    let profiles = if wants(PROFILES_CAP) { check_profiles(profiles.unwrap_or_default())? } else { Vec::new() };
    let envs = if wants(ENVS_CAP) { check_envs(envs.unwrap_or_default())? } else { Vec::new() };
    Ok(Content { snippets, profiles, envs })
}

/// Every name must be valid and appear once, and the lists and the texts must be short.
fn check_envs(items: Vec<EnvItem>) -> Result<Vec<EnvItem>, String> {
    if items.len() > MAX_ENVS {
        return Err(format!("the plugin gave {} environments, the most is {MAX_ENVS}", items.len()));
    }
    let mut seen = HashSet::new();
    for e in &items {
        if !crate::config::is_valid_name(&e.name) {
            return Err(format!("the plugin gave an environment with the name {:?}: use letters, digits, - _ . only", e.name));
        }
        if !seen.insert(e.name.as_str()) {
            return Err(format!("the plugin gave the environment {} twice", e.name));
        }
        let lists = [&e.patterns, &e.features, &e.guard];
        let texts = lists.iter().flat_map(|l| l.iter()).chain([&e.label, &e.color]);
        if lists.iter().any(|l| l.len() > MAX_NAMES) || texts.into_iter().any(|t| t.len() > MAX_TEXT) {
            return Err(format!("the environment {} has too many entries or a text that is too long", e.name));
        }
    }
    Ok(items)
}

/// The environments of the plugins as environments of sx, named `<plugin>/<name>`.
pub fn envs(dir: &Path) -> BTreeMap<String, crate::config::Env> {
    let mut out = BTreeMap::new();
    for (plugin, entry) in load(dir) {
        for e in entry.content.envs {
            let env = crate::config::Env { label: e.label, color: e.color, patterns: e.patterns, features: e.features, guard: e.guard };
            out.insert(format!("{plugin}/{}", e.name), env);
        }
    }
    out
}

/// A name that a profile uses for a snippet or a theme: a name of the user, or `<plugin>/<name>`.
fn valid_ref(name: &str) -> bool {
    let valid = |s: &str| crate::config::is_valid_name(s);
    match name.split_once('/') {
        Some((plugin, rest)) => check_name(plugin).is_ok() && valid(rest),
        None => valid(name),
    }
}

/// Every name must be valid and appear once, and so must the names in a profile.
fn check_profiles(items: Vec<ProfileItem>) -> Result<Vec<ProfileItem>, String> {
    if items.len() > MAX_PROFILES {
        return Err(format!("the plugin gave {} profiles, the most is {MAX_PROFILES}", items.len()));
    }
    let mut seen = HashSet::new();
    for p in &items {
        if !crate::config::is_valid_name(&p.name) {
            return Err(format!("the plugin gave a profile with the name {:?}: use letters, digits, - _ . only", p.name));
        }
        if !seen.insert(p.name.as_str()) {
            return Err(format!("the plugin gave the profile {} twice", p.name));
        }
        if p.snippets.len() > MAX_NAMES || p.themes.len() > MAX_NAMES {
            return Err(format!("the profile {} has more than {MAX_NAMES} snippets or themes", p.name));
        }
        if let Some(bad) = p.snippets.iter().chain(&p.themes).chain(&p.prompt).find(|n| !valid_ref(n)) {
            return Err(format!("the profile {} has the name {bad:?}: use letters, digits, - _ . only", p.name));
        }
    }
    Ok(items)
}

/// The profiles of the plugins as profiles of sx, named `<plugin>/<name>`. A name with no `/` in
/// `snippets` and `themes` is a snippet of the plugin, and so is a `.prompt` in `prompt`.
pub fn profiles(dir: &Path) -> BTreeMap<String, crate::config::Profile> {
    let own = |plugin: &str, n: &str| if n.contains('/') { n.to_string() } else { format!("{plugin}/{n}") };
    let mut out = BTreeMap::new();
    for (plugin, entry) in load(dir) {
        for p in entry.content.profiles {
            let profile = crate::config::Profile {
                snippets: p.snippets.iter().map(|n| own(&plugin, n)).collect(),
                prompt: p.prompt.as_deref().map(|n| if n.ends_with(".prompt") { own(&plugin, n) } else { n.to_string() }),
                themes: p.themes.iter().map(|n| if n.ends_with(".prompt") { own(&plugin, n) } else { n.to_string() }).collect(),
                title: p.title,
                marks: p.marks,
            };
            out.insert(format!("{plugin}/{}", p.name), profile);
        }
    }
    out
}

/// Every name must be valid and appear once.
fn check_snippets(items: Vec<SnippetItem>) -> Result<Vec<SnippetItem>, String> {
    if items.len() > MAX_SNIPPETS {
        return Err(format!("the plugin gave {} snippets, the most is {MAX_SNIPPETS}", items.len()));
    }
    let mut seen = HashSet::new();
    for s in &items {
        if !crate::config::is_valid_name(&s.name) {
            return Err(format!("the plugin gave a snippet with the name {:?}: use letters, digits, - _ . only", s.name));
        }
        if !seen.insert(s.name.as_str()) {
            return Err(format!("the plugin gave the snippet {} twice", s.name));
        }
    }
    if size(&items) > MAX_BYTES {
        return Err(format!("the snippets of the plugin have {} bytes, the most is {MAX_BYTES}", size(&items)));
    }
    Ok(items)
}

/// The approved snippets of every plugin. A damaged file, and an entry with a name that is not
/// valid, give nothing.
pub fn load(dir: &Path) -> Cache {
    let Ok(text) = std::fs::read_to_string(cache_path(dir)) else { return Cache::new() };
    let Ok(mut cache) = serde_json::from_str::<Cache>(&text) else { return Cache::new() };
    cache.retain(|plugin, _| check_name(plugin).is_ok());
    for entry in cache.values_mut() {
        entry.content.snippets.retain(|s| crate::config::is_valid_name(&s.name));
        entry.content.envs.retain(|e| crate::config::is_valid_name(&e.name));
        entry.content.profiles.retain(|p| {
            crate::config::is_valid_name(&p.name) && p.snippets.iter().chain(&p.themes).chain(&p.prompt).all(|n| valid_ref(n))
        });
    }
    cache
}

pub fn save(dir: &Path, cache: &Cache) -> std::io::Result<()> {
    std::fs::create_dir_all(dir.join("plugins"))?;
    let text = serde_json::to_string(cache).map_err(std::io::Error::other)?;
    write_atomic(&cache_path(dir), text.as_bytes())
}

/// Keeps the content that the user approved for a plugin. Nothing removes the entry.
pub fn store(dir: &Path, plugin: &str, content: Content) -> std::io::Result<()> {
    let mut cache = load(dir);
    if content.is_empty() {
        cache.remove(plugin);
    } else {
        cache.insert(plugin.to_string(), Entry { content, changed: false });
    }
    save(dir, &cache)
}

/// Removes what sx keeps for a plugin.
pub fn forget(dir: &Path, plugin: &str) {
    let mut cache = load(dir);
    if cache.remove(plugin).is_some() {
        let _ = save(dir, &cache);
    }
}

/// The names of the approved snippets, as `<plugin>/<snippet>`.
pub fn names(dir: &Path) -> Vec<String> {
    load(dir).into_iter().flat_map(|(plugin, e)| e.content.snippets.into_iter().map(move |s| format!("{plugin}/{}", s.name))).collect()
}

/// The text of one approved snippet, by its name `<plugin>/<snippet>`.
pub fn read(dir: &Path, name: &str) -> Option<String> {
    let (plugin, snippet) = name.split_once('/')?;
    load(dir).remove(plugin)?.content.snippets.into_iter().find(|s| s.name == snippet).map(|s| s.content)
}

/// What a refresh found for one plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub count: usize,
    pub profiles: usize,
    pub envs: usize,
    pub bytes: usize,
    /// The text is not the text that the user approved.
    pub changed: bool,
}

/// What a plugin gave, compared with what the user approved.
pub fn found(content: &Content, spec: &PluginSpec) -> Found {
    Found {
        count: content.snippets.len(),
        profiles: content.profiles.len(),
        envs: content.envs.len(),
        bytes: size(&content.snippets),
        changed: hash(content) != spec.approved_hash,
    }
}

/// Marks the plugins whose content differs from the approved one, and drops the entry of a plugin that
/// is not on any more. The hosts refresh calls it with what the plugins answered.
pub fn mark_changed(cfg: &Config, dir: &Path, results: &[(String, Result<Found, String>)]) {
    let mut cache = load(dir);
    let before = cache.clone();
    for (name, result) in results {
        if let (Ok(f), Some(entry)) = (result, cache.get_mut(name)) {
            entry.changed = f.changed;
        }
    }
    cache.retain(|name, _| cfg.plugins.get(name).is_some_and(|s| s.enabled));
    if cache != before {
        let _ = save(dir, &cache);
    }
}

#[cfg(test)]
mod tests;
