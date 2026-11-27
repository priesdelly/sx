//! Plugins: programs in any language that give sx hosts, snippets, profiles and envs.
//!
//! A plugin is a command. sx and the plugin send each other JSON lines, see [`proto`]. The way the
//! lines travel is a [`transport::Transport`], and the first one runs the command and uses stdin and
//! stdout. The guide for plugin authors is `docs/plugins.md`.

// The commands and the screens that use this module come in the next commits.
#![allow(dead_code)]

pub mod cmd;
pub mod hosts;
pub mod proto;
pub mod snippets;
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

/// The transport that runs the command of a plugin.
pub fn transport_for(name: &str, spec: &PluginSpec, home: &std::path::Path) -> transport::StdioTransport {
    let mut t = transport::StdioTransport::new(name, spec.command.clone());
    t.home = Some(home.to_path_buf());
    t.pass_env = spec.pass_env.clone();
    t
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod cmd_tests;
#[cfg(test)]
mod hosts_tests;
#[cfg(test)]
mod snippets_tests;
