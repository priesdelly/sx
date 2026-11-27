//! The content that plugins give and the user approved.
//!
//! That is snippets and profiles. They are read-only, and they go to the server like those of the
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

use super::proto::{ProfileItem, Reply, Request, SnippetItem};
use super::spec::{PluginSpec, check_name};
use super::transport::Transport;
use super::trust::{self, Item};
use crate::config::{Config, write_atomic};

pub const CAP: &str = "snippets";
pub const PROFILES_CAP: &str = "profiles";

/// Whether any of the capabilities gives content.
pub fn gives_content(caps: &[String]) -> bool {
    caps.iter().any(|c| c == CAP || c == PROFILES_CAP)
}

/// The most profiles that one plugin may have, and the most names in one of them.
pub const MAX_PROFILES: usize = 100;
pub const MAX_NAMES: usize = 200;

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
}

impl Content {
    pub fn is_empty(&self) -> bool {
        self.snippets.is_empty() && self.profiles.is_empty()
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
    trust::content_hash(&all)
}

/// The bytes of text in the snippets.
pub fn size(items: &[SnippetItem]) -> usize {
    items.iter().map(|s| s.content.len()).sum()
}

/// Asks the plugin for what it gives in `caps`. The plugin gets no approval check here, because the
/// user needs the content to decide.
pub fn fetch(spec: &PluginSpec, transport: &mut dyn Transport, caps: &[String]) -> Result<Content, String> {
    let snippets = if caps.iter().any(|c| c == CAP) { fetch_snippets(spec, transport)? } else { Vec::new() };
    let profiles = if caps.iter().any(|c| c == PROFILES_CAP) { fetch_profiles(spec, transport)? } else { Vec::new() };
    Ok(Content { snippets, profiles })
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
fn fetch_profiles(spec: &PluginSpec, transport: &mut dyn Transport) -> Result<Vec<ProfileItem>, String> {
    let run = transport.exchange(&[Request::Profiles {}], spec.timeout()).map_err(|e| e.to_string())?;
    if !run.hello.caps.iter().any(|c| c == PROFILES_CAP) {
        return Err("the plugin does not offer profiles".into());
    }
    let items = match run.replies.into_iter().next() {
        Some(Reply::Profiles { profiles }) => profiles,
        Some(Reply::Error { code, message }) => return Err(format!("the plugin refused: {} ({message})", code.as_str())),
        _ => return Err("the plugin did not answer the profiles request".into()),
    };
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
fn fetch_snippets(spec: &PluginSpec, transport: &mut dyn Transport) -> Result<Vec<SnippetItem>, String> {
    let run = transport.exchange(&[Request::Snippets {}], spec.timeout()).map_err(|e| e.to_string())?;
    if !run.hello.caps.iter().any(|c| c == CAP) {
        return Err("the plugin does not offer snippets".into());
    }
    let items = match run.replies.into_iter().next() {
        Some(Reply::Snippets { snippets }) => snippets,
        Some(Reply::Error { code, message }) => return Err(format!("the plugin refused: {} ({message})", code.as_str())),
        _ => return Err("the plugin did not answer the snippets request".into()),
    };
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
    pub bytes: usize,
    /// The text is not the text that the user approved.
    pub changed: bool,
}

/// Asks every plugin that is on with `snippets` approved, and marks the ones whose text changed.
pub fn refresh(cfg: &Config, dir: &Path) -> Vec<(String, Result<Found, String>)> {
    refresh_with(cfg, dir, &mut |name, spec| Box::new(super::transport_for(name, spec, dir)))
}

pub fn refresh_with(cfg: &Config, dir: &Path, make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>) -> Vec<(String, Result<Found, String>)> {
    let mut cache = load(dir);
    let mut out = Vec::new();
    for (name, spec) in super::ordered(cfg) {
        if !spec.enabled || !gives_content(&spec.caps) {
            continue;
        }
        let result = fetch(spec, &mut *make(name, spec), &spec.caps).map(|content| {
            let changed = hash(&content) != spec.approved_hash;
            if let Some(entry) = cache.get_mut(name) {
                entry.changed = changed;
            }
            Found { count: content.snippets.len(), profiles: content.profiles.len(), bytes: size(&content.snippets), changed }
        });
        out.push((name.to_string(), result));
    }
    // A plugin that was asked and gave the approved text is not changed, and an entry of a plugin
    // that is not on any more is gone.
    cache.retain(|name, _| cfg.plugins.get(name).is_some_and(|s| s.enabled));
    let _ = save(dir, &cache);
    out
}
