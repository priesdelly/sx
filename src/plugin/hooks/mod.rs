//! Connection hooks: a plugin that is told about a connection.
//!
//! `hook.before_connect` runs before sx starts ssh. The plugin can refuse the connection (`block`) or
//! add ssh options. `hook.after_disconnect` runs when ssh has ended, and its answer does not matter.
//!
//! A plugin that fails never stops a connection: sx warns and goes on. Only an answer that says `block`
//! stops it. A plugin sees the target host only: its name, host name, user, port, environment and
//! source. It does not see the ssh arguments of the user.

use std::time::Duration;

use super::proto::{HookAction, Reply, Request};
use super::spec::PluginSpec;
use super::transport::Transport;
use crate::config::Config;

pub const BEFORE_CAP: &str = "hook.before_connect";
pub const AFTER_CAP: &str = "hook.after_disconnect";

/// The time that a hook has.
pub const BEFORE_TIMEOUT: Duration = Duration::from_secs(10);
pub const AFTER_TIMEOUT: Duration = Duration::from_secs(3);

/// The longest reason of a `block` that sx shows.
const MAX_REASON: usize = 200;

/// The host that a connection goes to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub host: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// The name of the environment of the host.
    pub env: Option<String>,
    /// `config`, `known_hosts` or the name of a plugin.
    pub source: Option<String>,
}

/// What the `before_connect` hooks decided.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allow,
    Block { plugin: String, reason: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Before {
    pub verdict: Verdict,
    /// The ssh arguments that the plugins add, checked. They go after the ones of the user.
    pub ssh_args: Vec<String>,
    /// The profile and the environment that a plugin set for this connection. The last plugin that
    /// sets one wins. sx has not checked that they exist.
    pub profile: Option<String>,
    pub env: Option<String>,
    /// The snippets that the plugins force for this connection, each one a snippet of its own plugin.
    pub snippets: Vec<String>,
    /// What went wrong with a plugin, one line each. The connection goes on.
    pub warnings: Vec<String>,
}

/// The options that a hook may not set. `ProxyCommand`, `LocalCommand` and `KnownHostsCommand` run a
/// program, `RemoteCommand`, `SetEnv` and `SendEnv` belong to sx, and `Include` reads a file.
const DENIED_OPTIONS: &[&str] = &["proxycommand", "localcommand", "permitlocalcommand", "remotecommand", "knownhostscommand", "setenv", "sendenv", "include"];

/// The ssh flags that take a value as the next word.
const VALUE_FLAGS: &[&str] = &["-J", "-L", "-R", "-D", "-i", "-p", "-l"];

fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 500 && !s.chars().any(char::is_control)
}

fn check_option(option: &str) -> Result<(), String> {
    let key = option.split(|c: char| c == '=' || c.is_whitespace()).next().unwrap_or_default();
    if DENIED_OPTIONS.contains(&key.to_ascii_lowercase().as_str()) {
        return Err(format!("the option {key} is not allowed"));
    }
    if key.len() == option.len() || !plain(option) {
        return Err(format!("{option:?} is not an option with a value"));
    }
    Ok(())
}

/// Says if the ssh arguments of a hook are allowed: `-o Key=Value` for any key that is not denied,
/// and `-J`, `-L`, `-R`, `-D`, `-i`, `-p` and `-l` with a value. Nothing else is.
pub fn check_ssh_args(args: &[String]) -> Result<(), String> {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or_else(|| format!("{word} has no value"));
        if word == "-o" {
            check_option(value()?)?;
        } else if let Some(option) = word.strip_prefix("-o").filter(|o| !o.is_empty()) {
            check_option(option)?;
        } else if VALUE_FLAGS.contains(&word.as_str()) {
            let v = value()?;
            if !plain(v) {
                return Err(format!("{word} has a value that is not valid"));
            }
        } else {
            return Err(format!("{word:?} is not allowed"));
        }
    }
    Ok(())
}

fn reason_text(s: &str) -> String {
    let text: String = s.chars().filter(|c| !c.is_control()).take(MAX_REASON).collect();
    if text.trim().is_empty() { "refused by the plugin".to_string() } else { text.trim().to_string() }
}

/// Asks the plugins in order. The first one that says `block` ends it. The ssh arguments of the
/// others add up.
pub fn before_with(plugins: &[(String, PluginSpec)], target: &Target, make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>) -> Before {
    let mut out = Before { verdict: Verdict::Allow, ssh_args: Vec::new(), profile: None, env: None, snippets: Vec::new(), warnings: Vec::new() };
    for (name, spec) in plugins {
        let mut transport = make(name, spec);
        let request = Request::BeforeConnect {
            host: target.host.clone(),
            hostname: target.hostname.clone(),
            user: target.user.clone(),
            port: target.port,
            env: target.env.clone(),
            source: target.source.clone(),
        };
        let run = match transport.exchange(&[request], BEFORE_TIMEOUT) {
            Ok(run) if run.hello.caps.iter().any(|c| c == BEFORE_CAP) => run,
            Ok(_) => {
                out.warnings.push(format!("{name}: the plugin does not offer {BEFORE_CAP}"));
                continue;
            }
            Err(e) => {
                out.warnings.push(format!("{name}: {e}"));
                continue;
            }
        };
        match run.replies.into_iter().next() {
            Some(Reply::BeforeConnect { action: HookAction::Block, reason, .. }) => {
                out.verdict = Verdict::Block { plugin: name.clone(), reason: reason_text(&reason) };
                return out;
            }
            Some(Reply::BeforeConnect { action: HookAction::Allow, ssh_args, profile, env, snippets, .. }) => {
                match check_ssh_args(&ssh_args) {
                    Ok(()) => out.ssh_args.extend(ssh_args),
                    Err(e) => out.warnings.push(format!("{name}: its ssh arguments are left out: {e}")),
                }
                let word = |s: &String| !s.is_empty() && s.len() <= 255 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'));
                out.profile = profile.filter(word).or(out.profile.take());
                out.env = env.filter(word).or(out.env.take());
                let own = format!("{name}/");
                for s in snippets.into_iter().filter(|s| word(s) && s.starts_with(&own)) {
                    if !out.snippets.contains(&s) {
                        out.snippets.push(s);
                    }
                }
            }
            Some(Reply::Error { code, message }) => out.warnings.push(format!("{name}: the plugin refused: {} ({message})", code.as_str())),
            _ => out.warnings.push(format!("{name}: the plugin did not answer the hook")),
        }
    }
    out
}

/// The target of a connection to `typed`, which is the host as the user typed it (`user@name`).
/// A host that sx does not know has only the name, and the user if one was typed.
pub fn target_for(cfg: &Config, dir: &std::path::Path, home: Option<&std::path::Path>, typed: &str) -> Target {
    let (typed_user, name) = match typed.rsplit_once('@') {
        Some((u, h)) if !u.is_empty() => (Some(u.to_string()), h),
        _ => (None, typed),
    };
    let known = crate::plugin::hosts::load_with_plugins(home, cfg, dir).into_iter().find(|h| h.alias == name);
    let prefs = cfg.hosts.get(name);
    let pick = |own: Option<&str>| own.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    Target {
        host: name.to_string(),
        hostname: known.as_ref().and_then(|h| h.hostname.clone()),
        user: typed_user.or_else(|| pick(prefs.map(|p| p.user.as_str()))).or_else(|| known.as_ref().and_then(|h| h.user.clone())),
        port: pick(prefs.map(|p| p.port.as_str())).or_else(|| known.as_ref().and_then(|h| h.port.clone())).and_then(|p| p.parse().ok()),
        // An environment that a plugin set wins over the tag of the user.
        env: known.as_ref().and_then(|h| h.info.env.clone()).filter(|e| cfg.env(e).is_some()).or_else(|| cfg.env_of(name).map(|(n, _)| n.to_string())),
        source: known.map(|h| h.source.label().to_string()),
    }
}

/// The plugins that are on and approved for a hook, in order.
pub fn active(cfg: &Config, cap: &str) -> Vec<(String, PluginSpec)> {
    super::ordered(cfg).into_iter().filter(|(_, s)| s.enabled && s.caps.iter().any(|c| c == cap)).map(|(n, s)| (n.to_string(), s.clone())).collect()
}

pub fn before(cfg: &Config, dir: &std::path::Path, target: &Target) -> Before {
    before_with(&active(cfg, BEFORE_CAP), target, &mut |name, spec| super::transport_for(name, spec, dir))
}

/// Tells the plugins that a connection ended. It returns a warning for each plugin that failed.
pub fn after_with(
    plugins: &[(String, PluginSpec)],
    target: &Target,
    exit_code: i32,
    duration_ms: u64,
    make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (name, spec) in plugins {
        let request = Request::AfterDisconnect { host: target.host.clone(), exit_code, duration_ms };
        match make(name, spec).exchange(&[request], AFTER_TIMEOUT) {
            Ok(run) if run.hello.caps.iter().any(|c| c == AFTER_CAP) => {}
            Ok(_) => warnings.push(format!("{name}: the plugin does not offer {AFTER_CAP}")),
            Err(e) => warnings.push(format!("{name}: {e}")),
        }
    }
    warnings
}

pub fn after(cfg: &Config, dir: &std::path::Path, target: &Target, exit_code: i32, duration_ms: u64) -> Vec<String> {
    after_with(&active(cfg, AFTER_CAP), target, exit_code, duration_ms, &mut |name, spec| super::transport_for(name, spec, dir))
}

#[cfg(test)]
mod tests;
