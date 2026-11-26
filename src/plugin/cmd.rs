//! The `sx plugin` commands.
//!
//! The functions that change the config or ask a plugin take a `Config` and a [`Transport`], so a
//! test can run them without a process. `run` is the part that reads the arguments, the terminal
//! and the config directory.

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use crate::config::{self, Config};
use crate::log;

use super::hosts;
use super::proto::KNOWN_CAPS;
use super::spec::{PluginSpec, check_command, check_name};
use super::transport::Transport;
use super::trust::{self, Approval};
use super::transport_for;

pub const USAGE: &str = "usage: sx plugin list | add <name> -- <command> [args] | remove <name> | enable <name> [--yes] | disable <name> | status [name] | refresh [name]";

/// The hash of what the plugins of this sx version send to a server. No capability sends content
/// yet, so it is the hash of nothing.
fn current_hash(_name: &str) -> String {
    trust::content_hash(&[])
}

pub fn add(cfg: &mut Config, name: &str, command: Vec<String>) -> Result<(), String> {
    check_name(name)?;
    check_command(&command)?;
    if cfg.plugins.contains_key(name) {
        return Err(format!("a plugin named {name} exists, remove it first"));
    }
    cfg.plugins.insert(name.to_string(), PluginSpec { command, ..PluginSpec::default() });
    Ok(())
}

pub fn remove(cfg: &mut Config, name: &str) -> Result<(), String> {
    cfg.plugins.remove(name).map(|_| ()).ok_or_else(|| format!("no plugin named {name}"))
}

/// Turns the plugin off. What the user approved is dropped, so turning it on again asks again.
pub fn disable(cfg: &mut Config, name: &str) -> Result<(), String> {
    let spec = cfg.plugins.get_mut(name).ok_or_else(|| format!("no plugin named {name}"))?;
    spec.enabled = false;
    spec.caps.clear();
    spec.approved_hash.clear();
    Ok(())
}

/// What the user is asked to approve.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub name: String,
    pub command: Vec<String>,
    /// What the plugin calls itself, and its version.
    pub title: String,
    /// The capabilities that the user approves by saying yes.
    pub grant: Vec<String>,
    /// Capabilities that the plugin offers and this sx does not have.
    pub ignored: Vec<String>,
}

/// Starts the plugin once, to see what it offers.
pub fn review(cfg: &Config, name: &str, transport: &mut dyn Transport) -> Result<Review, String> {
    let spec = cfg.plugins.get(name).ok_or_else(|| format!("no plugin named {name}"))?;
    let run = transport.exchange(&[], spec.timeout()).map_err(|e| e.to_string())?;
    let (grant, ignored) = run.hello.caps.iter().cloned().partition(|c| KNOWN_CAPS.contains(&c.as_str()));
    let title = if run.hello.version.is_empty() { run.hello.name.clone() } else { format!("{} {}", run.hello.name, run.hello.version) };
    Ok(Review { name: name.to_string(), command: spec.command.clone(), title, grant, ignored })
}

pub fn show(r: &Review) -> String {
    let mut out = format!("plugin {} ({})\ncommand: {}\n", r.name, r.title, quote_all(&r.command));
    if r.grant.is_empty() {
        out.push_str("it offers nothing that this sx can use\n");
    } else {
        out.push_str(&format!("it can: {}\n", r.grant.join(", ")));
    }
    if !r.ignored.is_empty() {
        out.push_str(&format!("not supported by this sx, ignored: {}\n", r.ignored.join(", ")));
    }
    out
}

/// Turns the plugin on with what the user saw in the review.
pub fn approve(cfg: &mut Config, r: &Review) -> Result<(), String> {
    let spec = cfg.plugins.get_mut(&r.name).ok_or_else(|| format!("no plugin named {}", r.name))?;
    spec.enabled = true;
    spec.caps = r.grant.clone();
    spec.approved_hash = current_hash(&r.name);
    Ok(())
}

/// What a live check of one plugin found, as lines for the screen.
pub fn status(cfg: &Config, name: &str, transport: &mut dyn Transport) -> Result<Vec<String>, String> {
    let spec = cfg.plugins.get(name).ok_or_else(|| format!("no plugin named {name}"))?;
    let state = match trust::approval(spec, &current_hash(name)) {
        Approval::Off => "off",
        Approval::Approved => "on",
        Approval::Changed => "on, the content changed and needs a new approval",
    };
    let mut lines = vec![format!("{name}: {state}"), format!("  command: {}", quote_all(&spec.command))];
    match transport.exchange(&[], spec.timeout()) {
        Ok(run) => {
            let title = if run.hello.version.is_empty() { run.hello.name.clone() } else { format!("{} {}", run.hello.name, run.hello.version) };
            lines.push(format!("  answers as {title}, protocol {}", run.hello.protocol));
            for cap in &run.hello.caps {
                let mark = if !KNOWN_CAPS.contains(&cap.as_str()) {
                    "not supported by this sx"
                } else if spec.caps.contains(cap) {
                    "approved"
                } else {
                    "not approved"
                };
                lines.push(format!("  offers {cap}: {mark}"));
            }
        }
        Err(e) => lines.push(format!("  fails: {e}")),
    }
    Ok(lines)
}

/// Adds what the plugin wrote on stderr to the lines, when there is any.
fn with_stderr(mut lines: Vec<String>, stderr: &str) -> Vec<String> {
    let text = stderr.trim();
    if !text.is_empty() {
        lines.push("  stderr:".to_string());
        lines.extend(text.lines().take(10).map(|l| format!("    {l}")));
    }
    lines
}

fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'') {
        arg.to_string()
    } else {
        format!("{arg:?}")
    }
}

pub fn quote_all(command: &[String]) -> String {
    command.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
}

fn fail(msg: impl AsRef<str>) -> ExitCode {
    log::error(msg);
    ExitCode::FAILURE
}

fn ask(question: &str) -> bool {
    eprint!("{question} (y/N) ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// `sx plugin ...`
pub fn run(args: &[String]) -> ExitCode {
    let Some(dir) = config::config_dir() else { return fail("cannot find the config directory: set $SX_HOME") };
    let mut cfg = match Config::load(&dir) {
        Ok(c) => c,
        Err(e) => return fail(e.to_string()),
    };
    let save = |cfg: &Config| match cfg.save(&dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(format!("cannot save the config: {e}")),
    };
    let rest: Vec<&str> = args.iter().map(String::as_str).collect();
    match rest.as_slice() {
        [] | ["list"] => {
            if cfg.plugins.is_empty() {
                println!("no plugins. Add one with: sx plugin add <name> -- <command>");
            }
            for (name, spec) in &cfg.plugins {
                let state = match trust::approval(spec, &current_hash(name)) {
                    Approval::Off => "off",
                    Approval::Approved => "on",
                    Approval::Changed => "changed",
                };
                println!("{name:<16} {state:<8} {}", quote_all(&spec.command));
            }
            ExitCode::SUCCESS
        }
        ["add", name, "--", command @ ..] => match add(&mut cfg, name, command.iter().map(|s| s.to_string()).collect()) {
            Ok(()) => {
                let code = save(&cfg);
                if code == ExitCode::SUCCESS {
                    log::ok_out(format!("added {name}, it is off until you run: sx plugin enable {name}"));
                }
                code
            }
            Err(e) => fail(e),
        },
        ["add", ..] => fail("usage: sx plugin add <name> -- <command> [args]"),
        ["remove", name] => match remove(&mut cfg, name) {
            Ok(()) => {
                hosts::forget(&dir, name);
                save(&cfg)
            }
            Err(e) => fail(e),
        },
        ["disable", name] => match disable(&mut cfg, name) {
            Ok(()) => {
                hosts::forget(&dir, name);
                save(&cfg)
            }
            Err(e) => fail(e),
        },
        ["refresh"] | ["refresh", _] => {
            let names: Vec<String> = match rest.as_slice() {
                [_, name] => vec![name.to_string()],
                _ => cfg.plugins.iter().filter(|(_, s)| s.enabled).map(|(n, _)| n.clone()).collect(),
            };
            if names.is_empty() {
                println!("no plugin is on");
            }
            let mut bad = false;
            for name in names {
                let Some(spec) = cfg.plugins.get(&name) else { return fail(format!("no plugin named {name}")) };
                let mut transport = transport_for(&name, spec, &dir);
                match hosts::refresh(&dir, &name, spec, &mut transport) {
                    Ok(got) if got.dropped == 0 => println!("{name}: {} hosts", got.hosts.len()),
                    Ok(got) => println!("{name}: {} hosts, {} left out because they are not valid", got.hosts.len(), got.dropped),
                    Err(e) => {
                        bad = true;
                        log::error(with_stderr(vec![format!("{name}: {e}")], &transport.stderr).join("
"));
                    }
                }
            }
            if bad { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        ["enable", name, flags @ ..] if flags.iter().all(|f| *f == "--yes") => {
            let Some(spec) = cfg.plugins.get(*name) else { return fail(format!("no plugin named {name}")) };
            let mut transport = transport_for(name, spec, &dir);
            let r = match review(&cfg, name, &mut transport) {
                Ok(r) => r,
                Err(e) => return fail(with_stderr(vec![e], &transport.stderr).join("\n")),
            };
            eprint!("{}", show(&r));
            if r.grant.is_empty() {
                return fail("nothing to enable");
            }
            if flags.is_empty() {
                if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                    return fail("enabling asks you first: run it in a terminal, or add --yes");
                }
                if !ask("allow it?") {
                    eprintln!("sx: cancelled");
                    return ExitCode::FAILURE;
                }
            }
            if let Err(e) = approve(&mut cfg, &r) {
                return fail(e);
            }
            let code = save(&cfg);
            if code == ExitCode::SUCCESS {
                log::ok_out(format!("{name} is on"));
            }
            code
        }
        ["enable", ..] => fail("usage: sx plugin enable <name> [--yes]"),
        ["status"] | ["status", _] => {
            let names: Vec<String> = match rest.as_slice() {
                [_, name] => vec![name.to_string()],
                _ => cfg.plugins.keys().cloned().collect(),
            };
            if names.is_empty() {
                println!("no plugins");
            }
            let mut bad = false;
            for name in names {
                let Some(spec) = cfg.plugins.get(&name) else { return fail(format!("no plugin named {name}")) };
                let mut transport = transport_for(&name, spec, &dir);
                match status(&cfg, &name, &mut transport) {
                    Ok(lines) => {
                        bad |= lines.iter().any(|l| l.contains("fails:"));
                        println!("{}", with_stderr(lines, &transport.stderr).join("\n"));
                    }
                    Err(e) => return fail(e),
                }
            }
            if bad { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        _ => fail(USAGE),
    }
}
