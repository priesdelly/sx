//! Plugins: programs in any language that give sx hosts, snippets, profiles and envs.
//!
//! A plugin is a command. sx and the plugin send each other JSON lines, see [`proto`]. The way the
//! lines travel is a [`transport::Transport`], and the first one runs the command and uses stdin and
//! stdout. The guide for plugin authors is `docs/plugins.md`.

// The commands and the screens that use this module come in the next commits.
#![allow(dead_code)]

pub mod proto;
pub mod spec;
pub mod transport;
pub mod trust;

pub use spec::PluginSpec;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod trust_tests;
