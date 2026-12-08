//! Plugins: programs in any language that give sx hosts, snippets, profiles and envs.
//!
//! A plugin is a command. sx and the plugin send each other JSON lines, see [`proto`]. The way the
//! lines travel is a [`transport::Transport`], and the first one runs the command and uses stdin and
//! stdout. The guide for plugin authors is `docs/plugins.md`.

// The commands and the screens that use this module come in the next commits.
#![allow(dead_code)]

pub mod cmd;
pub mod content;
#[cfg(test)]
mod examples;
pub mod hooks;
pub mod hosts;
pub mod proto;
pub mod secret;
pub mod spec;
pub mod transport;
pub mod trust;

pub use spec::PluginSpec;

/// The plugins in the order in which they run: first those in `plugin_order`, then the rest in
/// alphabetical order.
pub fn ordered(cfg: &crate::config::Config) -> Vec<(&str, &PluginSpec)> {
    let mut out: Vec<(&str, &PluginSpec)> = Vec::new();
    for name in &cfg.plugin_order {
        if let Some(spec) = cfg.plugins.get(name)
            && !out.iter().any(|(n, _)| n == name)
        {
            out.push((name, spec));
        }
    }
    for (name, spec) in &cfg.plugins {
        if !out.iter().any(|(n, _)| n == name) {
            out.push((name, spec));
        }
    }
    out
}

/// The transport to a plugin: its command, or its URL.
pub fn transport_for(name: &str, spec: &PluginSpec, home: &std::path::Path) -> Box<dyn transport::Transport> {
    make(name, spec, home, false)
}

/// The transport for the review that the user answers. It never keeps the process, and it takes any
/// name and any URL, because the user is about to approve what the plugin is now.
pub fn review_transport(name: &str, spec: &PluginSpec, home: &std::path::Path) -> Box<dyn transport::Transport> {
    make(name, spec, home, true)
}

fn make(name: &str, spec: &PluginSpec, home: &std::path::Path, review: bool) -> Box<dyn transport::Transport> {
    if let Some(url) = &spec.url {
        let expect_name = Some(spec.approved_name.clone()).filter(|n| spec.enabled && !review && !n.is_empty());
        return Box::new(transport::websocket::WebSocketTransport {
            name: name.to_string(),
            url: url.clone(),
            token: spec.token.as_deref().map(|t| secret::open(home, t)),
            expect_name,
            approved: review || !spec.enabled || spec.approved_url == *url,
        });
    }
    Box::new(stdio_transport(name, spec, home, review))
}

/// The transport to a plugin that is a command.
pub(crate) fn stdio_transport(name: &str, spec: &PluginSpec, home: &std::path::Path, review: bool) -> transport::StdioTransport {
    let mut t = transport::StdioTransport::new(name, spec.command.clone());
    t.home = Some(home.to_path_buf());
    t.pass_env = spec.pass_env.clone();
    if spec.enabled && !review {
        t.keep = spec.caps.iter().any(|c| c == proto::CAP_PERSISTENT);
        t.expect_name = Some(spec.approved_name.clone()).filter(|n| !n.is_empty());
    }
    t
}

#[cfg(test)]
pub(crate) mod tests;
