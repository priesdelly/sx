//! The `sx plugin` commands.
//!
//! The functions that change the config or ask a plugin take a `Config` and a [`Transport`], so a
//! test can run them without a process. `run` is the part that reads the arguments, the terminal
//! and the config directory.

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use crate::config::{self, Config};
use crate::log;

use super::content::{self, Content};
use super::hosts;
use super::proto::KNOWN_CAPS;
use super::spec::{PluginSpec, check_command, check_name};
use super::transport::Transport;
use super::trust::{self, Approval};
use super::{review_transport, transport_for};

pub const USAGE: &str = "usage: sx plugin list | add [--yes] [--name <name>] -- <command> [args] | add [--yes] [--name <name>] --url <url> [--token <token>] | remove <name> | enable <name> [--yes] | disable <name> | status [name] | refresh | move <name> <first|last|up|down>";

pub fn add(cfg: &mut Config, name: &str, command: Vec<String>) -> Result<(), String> {
    check_name(name)?;
    check_command(&command)?;
    if cfg.plugins.contains_key(name) {
        return Err(format!("a plugin named {name} exists, remove it first"));
    }
    cfg.plugins.insert(name.to_string(), PluginSpec { command, ..PluginSpec::default() });
    cfg.plugin_order.retain(|n| n != name);
    cfg.plugin_order.push(name.to_string());
    Ok(())
}

/// Saves a plugin that is a WebSocket server. It is off.
pub fn add_url(cfg: &mut Config, name: &str, url: &str) -> Result<(), String> {
    check_name(name)?;
    super::spec::check_url(url)?;
    if cfg.plugins.contains_key(name) {
        return Err(format!("a plugin named {name} exists, remove it first"));
    }
    cfg.plugins.insert(name.to_string(), PluginSpec { url: Some(url.to_string()), ..PluginSpec::default() });
    cfg.plugin_order.retain(|n| n != name);
    cfg.plugin_order.push(name.to_string());
    Ok(())
}

/// Where a plugin is: its URL, or its command with quotes where a space needs them.
pub fn target(spec: &PluginSpec) -> String {
    spec.url.clone().unwrap_or_else(|| quote_all(&spec.command))
}

/// What `target` is.
pub fn target_label(spec: &PluginSpec) -> &'static str {
    if spec.url.is_some() { "url" } else { "command" }
}

pub fn remove(cfg: &mut Config, name: &str) -> Result<(), String> {
    super::transport::stop(name);
    cfg.plugin_order.retain(|n| n != name);
    cfg.plugins.remove(name).map(|_| ()).ok_or_else(|| format!("no plugin named {name}"))
}

/// Where `move` puts a plugin in the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    First,
    Last,
    Up,
    Down,
}

impl Place {
    pub fn parse(s: &str) -> Option<Place> {
        match s {
            "first" => Some(Place::First),
            "last" => Some(Place::Last),
            "up" => Some(Place::Up),
            "down" => Some(Place::Down),
            _ => None,
        }
    }
}

/// Changes the place of a plugin in the order. A plugin that is first cannot go up, and one that is
/// last cannot go down: that is no change.
pub fn move_plugin(cfg: &mut Config, name: &str, to: Place) -> Result<(), String> {
    let mut names: Vec<String> = super::ordered(cfg).into_iter().map(|(n, _)| n.to_string()).collect();
    let at = names.iter().position(|n| n == name).ok_or_else(|| format!("no plugin named {name}"))?;
    let target = match to {
        Place::First => 0,
        Place::Last => names.len() - 1,
        Place::Up => at.saturating_sub(1),
        Place::Down => (at + 1).min(names.len() - 1),
    };
    let moved = names.remove(at);
    names.insert(target, moved);
    cfg.plugin_order = names;
    Ok(())
}

/// Turns the plugin off. What the user approved is dropped, so turning it on again asks again.
pub fn disable(cfg: &mut Config, name: &str) -> Result<(), String> {
    let spec = cfg.plugins.get_mut(name).ok_or_else(|| format!("no plugin named {name}"))?;
    super::transport::stop(name);
    spec.enabled = false;
    spec.caps.clear();
    spec.approved_hash.clear();
    spec.approved_name.clear();
    spec.approved_url.clear();
    Ok(())
}

/// What the user is asked to approve.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub name: String,
    pub target: String,
    /// What `target` is: a command or a url.
    pub label: &'static str,
    /// The url, when the plugin is a WebSocket server. The user approves it.
    pub url: Option<String>,
    /// What the plugin calls itself, and its version.
    pub title: String,
    /// The name that the plugin gave in `hello`.
    pub answers_as: String,
    /// The capabilities that the user approves by saying yes.
    pub grant: Vec<String>,
    /// Capabilities that the plugin offers and this sx does not have.
    pub ignored: Vec<String>,
    /// What the user approves, for the capabilities in `grant`.
    pub content: Content,
}

/// Starts the plugin once, to see what it offers.
pub fn review(cfg: &Config, name: &str, transport: &mut dyn Transport) -> Result<Review, String> {
    let spec = cfg.plugins.get(name).ok_or_else(|| format!("no plugin named {name}"))?;
    review_spec(name, spec, transport)
}

/// Starts a plugin that is not saved yet, to see what it calls itself and what it offers. Its name
/// is the name that it gives, and it must be of the form `namespace.name`.
pub fn review_new(spec: &PluginSpec, transport: &mut dyn Transport) -> Result<Review, String> {
    let mut r = review_spec("", spec, transport)?;
    super::spec::check_plugin_id(&r.answers_as)?;
    r.name = r.answers_as.clone();
    Ok(r)
}

/// Saves a plugin that the user has seen in a review, and turns it on with what the review says.
pub fn install(cfg: &mut Config, spec: &PluginSpec, r: &Review) -> Result<(), String> {
    match &spec.url {
        Some(url) => {
            add_url(cfg, &r.name, url)?;
            if let Some(saved) = cfg.plugins.get_mut(&r.name) {
                saved.token = spec.token.clone();
            }
        }
        None => add(cfg, &r.name, spec.command.clone())?,
    }
    approve(cfg, r)
}

fn review_spec(name: &str, spec: &PluginSpec, transport: &mut dyn Transport) -> Result<Review, String> {
    let run = transport.exchange(&[], spec.timeout()).map_err(|e| e.to_string())?;
    let (grant, ignored): (Vec<String>, Vec<String>) = run.hello.caps.iter().cloned().partition(|c| KNOWN_CAPS.contains(&c.as_str()));
    let title = if run.hello.version.is_empty() { run.hello.name.clone() } else { format!("{} {}", run.hello.name, run.hello.version) };
    let content = content::fetch(spec, transport, &grant, true)?;
    Ok(Review {
        name: name.to_string(),
        target: target(spec),
        label: target_label(spec),
        url: spec.url.clone(),
        title,
        answers_as: run.hello.name.clone(),
        grant,
        ignored,
        content,
    })
}

/// What a capability lets a plugin do, for the question that the user answers.
fn describe(cap: &str) -> &'static str {
    match cap {
        "hosts" => "read your host list (names, host names, users, ports) and change it",
        "snippets" => "send the snippets below to your servers, as read-only snippets",
        "envs" => "add the environments below. They set a badge, a title, a confirmation and guarded commands for the hosts that have them, read-only",
        "profiles" => "add the profiles below, which choose a prompt and snippets for the hosts that use them, read-only",
        "hook.before_connect" => "run before every connection, see the host you connect to, refuse the connection, and add some ssh options (none that run a program)",
        "hook.after_disconnect" => "be told when a connection ends: the host, the exit code and how long it took",
        "session.persistent" => "keep running while sx runs, so it starts once and answers all the later requests",
        _ => "",
    }
}

pub fn show(r: &Review) -> String {
    // A blank line separates the blocks.
    let mut label = r.label.to_string();
    label[..1].make_ascii_uppercase();
    let mut out = format!("Plugin {} ({})\n{label}: {}\n\n", r.name, r.title, r.target);
    if r.grant.is_empty() {
        out.push_str("It offers nothing that this sx can use.\n");
    } else {
        out.push_str("Permissions:\n");
        for cap in &r.grant {
            out.push_str(&format!("  - {}\n", describe(cap)));
        }
    }
    if !r.content.profiles.is_empty() {
        out.push_str("\nProfiles:\n");
        for p in &r.content.profiles {
            let prompt = p.prompt.as_deref().unwrap_or("the prompt of the server");
            out.push_str(&format!("  - {}/{}  prompt: {prompt}, {} snippets\n", r.name, p.name, p.snippets.len()));
        }
    }
    if !r.content.envs.is_empty() {
        out.push_str("\nEnvironments:\n");
        for e in &r.content.envs {
            out.push_str(&format!("  - {}/{}  features: {}\n", r.name, e.name, e.features.join(", ")));
            if !e.guard.is_empty() {
                out.push_str(&format!("    Asks before these commands: {}\n", e.guard.join(", ")));
            }
        }
    }
    if !r.content.snippets.is_empty() {
        out.push_str(&format!("\nSnippets ({} bytes):\n", content::size(&r.content.snippets)));
        for s in &r.content.snippets {
            out.push_str(&format!("  - {}/{}  {} bytes\n", r.name, s.name, s.content.len()));
        }
    }
    if !r.ignored.is_empty() {
        out.push_str(&format!("\nNot supported by this sx, ignored: {}\n", r.ignored.join(", ")));
    }
    out
}

/// Turns the plugin on with what the user saw in the review.
pub fn approve(cfg: &mut Config, r: &Review) -> Result<(), String> {
    let spec = cfg.plugins.get_mut(&r.name).ok_or_else(|| format!("no plugin named {}", r.name))?;
    spec.enabled = true;
    spec.caps = r.grant.clone();
    spec.approved_hash = content::hash(&r.content);
    spec.approved_name = r.answers_as.clone();
    spec.approved_url = r.url.clone().unwrap_or_default();
    Ok(())
}

/// What a live check of one plugin found, as lines for the screen.
pub fn status(cfg: &Config, name: &str, transport: &mut dyn Transport) -> Result<Vec<String>, String> {
    let spec = cfg.plugins.get(name).ok_or_else(|| format!("no plugin named {name}"))?;
    // The text that the plugin gives now, when the user approved snippets.
    let live = if spec.enabled && content::gives_content(&spec.caps) { Some(content::fetch(spec, transport, &spec.caps, true)) } else { None };
    let current = match &live {
        Some(Ok(items)) => content::hash(items),
        _ => spec.approved_hash.clone(),
    };
    let state = match trust::approval(spec, &current) {
        Approval::Off => "off",
        Approval::Approved => "on",
        Approval::Changed => "on, the content changed: run sx plugin enable again to approve it",
    };
    let mut lines = vec![format!("{name}: {state}"), format!("  {}: {}", target_label(spec), target(spec))];
    match &live {
        Some(Ok(c)) => {
            if spec.caps.iter().any(|x| x == content::CAP) {
                lines.push(format!("  snippets: {}, {} bytes of at most {}", c.snippets.len(), content::size(&c.snippets), content::MAX_BYTES));
            }
            if spec.caps.iter().any(|x| x == content::PROFILES_CAP) {
                lines.push(format!("  profiles: {}", c.profiles.len()));
            }
            if spec.caps.iter().any(|x| x == content::ENVS_CAP) {
                lines.push(format!("  environments: {}", c.envs.len()));
            }
        }
        Some(Err(e)) => lines.push(format!("  fails: snippets: {e}")),
        None => {}
    }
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
                println!("no plugins. Add one with: sx plugin add -- <command>");
            }
            let cache = content::load(&dir);
            for (i, (name, spec)) in super::ordered(&cfg).into_iter().enumerate() {
                // A refresh marks a plugin whose snippets changed.
                let state = if !spec.enabled {
                    "off"
                } else if cache.get(name).is_some_and(|e| e.changed) {
                    "changed"
                } else {
                    "on"
                };
                println!("{:<3}{name:<16} {state:<8} {}", i + 1, target(spec));
            }
            ExitCode::SUCCESS
        }
        ["add", flags @ ..] => {
            let usage = "usage: sx plugin add [--yes] [--name <name>] -- <command> [args]  or  sx plugin add [--yes] [--name <name>] --url <url> [--token <token>]";
            let (mut yes, mut name, mut url, mut token, mut command) = (false, None, None, None, Vec::new());
            let mut it = flags.iter();
            while let Some(f) = it.next() {
                match *f {
                    "--yes" => yes = true,
                    "--name" => name = it.next().map(|s| s.to_string()),
                    "--url" => url = it.next().map(|s| s.to_string()),
                    "--token" => token = it.next().map(|s| s.to_string()),
                    "--" => {
                        command = it.map(|s| s.to_string()).collect();
                        break;
                    }
                    _ => return fail(usage),
                }
            }
            if url.is_some() == !command.is_empty() {
                return fail(usage);
            }
            let spec = match &url {
                Some(u) => {
                    if let Err(e) = super::spec::check_url(u) {
                        return fail(e);
                    }
                    let token = match token.filter(|t| !t.is_empty()).map(|t| super::secret::seal(&dir, &t)).transpose() {
                        Ok(t) => t,
                        Err(e) => return fail(e),
                    };
                    PluginSpec { url, token, ..PluginSpec::default() }
                }
                None => {
                    if let Err(e) = check_command(&command) {
                        return fail(e);
                    }
                    PluginSpec { command, ..PluginSpec::default() }
                }
            };
            let mut transport = review_transport("new", &spec, &dir);
            let mut r = match review_new(&spec, transport.as_mut()) {
                Ok(r) => r,
                Err(e) => {
                    return fail(with_stderr(vec![e], transport.stderr()).join(
                        "
",
                    ));
                }
            };
            if let Some(n) = name {
                if let Err(e) = check_name(&n) {
                    return fail(e);
                }
                r.name = n;
            }
            if cfg.plugins.contains_key(&r.name) {
                return fail(format!("a plugin named {} exists, remove it first", r.name));
            }
            eprint!("{}", show(&r));
            if r.grant.is_empty() {
                return fail("nothing to add");
            }
            if !yes {
                if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                    return fail("adding asks you first: run it in a terminal, or add --yes");
                }
                if !ask("allow it?") {
                    eprintln!("sx: cancelled");
                    return ExitCode::FAILURE;
                }
            }
            if let Err(e) = install(&mut cfg, &spec, &r) {
                return fail(e);
            }
            if let Err(e) = content::store(&dir, &r.name, r.content.clone()) {
                return fail(format!("cannot save the snippets: {e}"));
            }
            let code = save(&cfg);
            if code == ExitCode::SUCCESS {
                log::ok_out(format!("{} is on", r.name));
            }
            code
        }
        ["remove", name] => match remove(&mut cfg, name) {
            Ok(()) => {
                content::forget(&dir, name);
                save(&cfg)
            }
            Err(e) => fail(e),
        },
        ["disable", name] => match disable(&mut cfg, name) {
            Ok(()) => {
                content::forget(&dir, name);
                save(&cfg)
            }
            Err(e) => fail(e),
        },
        ["move", name, place] => match Place::parse(place) {
            Some(to) => match move_plugin(&mut cfg, name, to) {
                Ok(()) => save(&cfg),
                Err(e) => fail(e),
            },
            None => fail("usage: sx plugin move <name> <first|last|up|down>"),
        },
        ["refresh"] => {
            let active = hosts::active(&cfg);
            if active.is_empty() {
                println!("no plugin is on with hosts approved");
            }
            let (_, refreshed) = hosts::refresh(config::home_dir().as_deref(), &cfg, &dir, true);
            let mut snippets_ok = true;
            for (name, result) in &refreshed.content {
                match result {
                    Ok(f) if f.changed => {
                        snippets_ok = false;
                        log::warn(format!("{name}: the content is not what you approved, the approved content stays in use. Run: sx plugin enable {name}"));
                    }
                    Ok(f) => println!("{name}: {} snippets, {} bytes, {} profiles, {} environments", f.count, f.bytes, f.profiles, f.envs),
                    Err(e) => {
                        snippets_ok = false;
                        log::error(format!("{name}: snippets: {e}"));
                    }
                }
            }
            for (name, result) in &refreshed.results {
                match result {
                    Ok(info) if info.dropped == 0 => println!("{name}: {}", info.text()),
                    Ok(info) => println!("{name}: {}, and {} items left out because they are not valid or came twice", info.text(), info.dropped),
                    Err(e) => log::error(format!("{name}: {e}")),
                }
            }
            if let Some(name) = &refreshed.stopped_by {
                println!("{name} ended the chain, the plugins after it were not asked for hosts");
            }
            if refreshed.all_ok() && snippets_ok {
                ExitCode::SUCCESS
            } else if refreshed.all_ok() {
                ExitCode::FAILURE
            } else {
                log::warn("a plugin failed, so its changes to the hosts are not in the list");
                ExitCode::FAILURE
            }
        }
        ["enable", name, flags @ ..] if flags.iter().all(|f| *f == "--yes") => {
            let Some(spec) = cfg.plugins.get(*name) else { return fail(format!("no plugin named {name}")) };
            let mut transport = review_transport(name, spec, &dir);
            let r = match review(&cfg, name, transport.as_mut()) {
                Ok(r) => r,
                Err(e) => return fail(with_stderr(vec![e], transport.stderr()).join("\n")),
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
            if let Err(e) = content::store(&dir, name, r.content.clone()) {
                return fail(format!("cannot save the snippets: {e}"));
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
                _ => super::ordered(&cfg).into_iter().map(|(n, _)| n.to_string()).collect(),
            };
            if names.is_empty() {
                println!("no plugins");
            }
            let mut bad = false;
            for name in names {
                let Some(spec) = cfg.plugins.get(&name) else { return fail(format!("no plugin named {name}")) };
                let mut transport = transport_for(&name, spec, &dir);
                match status(&cfg, &name, transport.as_mut()) {
                    Ok(lines) => {
                        bad |= lines.iter().any(|l| l.contains("fails:"));
                        let lines = with_stderr(lines, transport.stderr());
                        println!("{}", lines.join("\n"));
                    }
                    Err(e) => return fail(e),
                }
            }
            if bad { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        _ => fail(USAGE),
    }
}

#[cfg(test)]
mod tests;
