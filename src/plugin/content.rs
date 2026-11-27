//! The content that plugins give and the user approved.
//!
//! Today that is snippets. A plugin snippet is read-only text that goes to the server like a snippet of the user. Its name is
//! `<plugin>/<snippet>`, so it never clashes with a file of the user. sx keeps the approved text in
//! `plugins/content.json` in the config directory, and never writes it to `snippets/`.
//!
//! The user approves the text when they enable the plugin. sx asks the plugin again at a refresh. If
//! the text is not the one that the user approved, sx keeps the approved text and marks the plugin as
//! changed, until the user approves again.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::proto::{Reply, Request, SnippetItem};
use super::spec::{PluginSpec, check_name};
use super::transport::Transport;
use super::trust::{self, Item};
use crate::config::{Config, write_atomic};

pub const CAP: &str = "snippets";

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
}

impl Content {
    pub fn is_empty(&self) -> bool {
        self.snippets.is_empty()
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
    let all: Vec<Item<'_>> = content.snippets.iter().map(|s| Item { kind: "snippet", name: &s.name, content: &s.content }).collect();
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
    Ok(Content { snippets })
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
        if !spec.enabled || !spec.caps.iter().any(|c| c == CAP) {
            continue;
        }
        let result = fetch(spec, &mut *make(name, spec), &spec.caps).map(|content| {
            let changed = hash(&content) != spec.approved_hash;
            if let Some(entry) = cache.get_mut(name) {
                entry.changed = changed;
            }
            Found { count: content.snippets.len(), bytes: size(&content.snippets), changed }
        });
        out.push((name.to_string(), result));
    }
    // A plugin that was asked and gave the approved text is not changed, and an entry of a plugin
    // that is not on any more is gone.
    cache.retain(|name, _| cfg.plugins.get(name).is_some_and(|s| s.enabled));
    let _ = save(dir, &cache);
    out
}
