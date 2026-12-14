//! `sx --on <hosts> [--jobs <n>] [ssh args] -- <command>`: runs one command on many hosts at the
//! same time. Each line of output starts with the name of its host.

use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::config::{self, Config};
use crate::ssh_config::HostEntry;
use crate::{SshOutcome, log};

/// How many hosts run at the same time when `--jobs` is not given.
const DEFAULT_JOBS: usize = 8;

const USAGE: &str = "usage: sx --on <hosts> [--jobs <n>] [ssh args] -- <command>";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    /// Host names and `env:<name>`, in the order typed.
    selectors: Vec<String>,
    jobs: usize,
    ssh_args: Vec<String>,
    command: Vec<String>,
}

/// Reads the arguments after `--on`. The command is everything after the first `--`.
fn parse(args: &[String]) -> Result<Plan, String> {
    let Some(first) = args.first().filter(|a| !a.starts_with('-')) else { return Err(format!("--on needs the hosts\n{USAGE}")) };
    let selectors: Vec<String> = first.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
    if selectors.is_empty() {
        return Err(format!("--on needs the hosts\n{USAGE}"));
    }
    let mut jobs = DEFAULT_JOBS;
    let mut ssh_args = Vec::new();
    let mut rest = args[1..].iter();
    let mut command = None;
    while let Some(a) = rest.next() {
        if a == "--" {
            command = Some(rest.cloned().collect::<Vec<String>>());
            break;
        }
        let value = if a == "--jobs" {
            Some(rest.next().ok_or("--jobs needs a number")?.as_str())
        } else {
            a.strip_prefix("--jobs=")
        };
        match value {
            Some(v) => jobs = v.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| format!("--jobs needs a number above 0, not {v}"))?,
            None => ssh_args.push(a.clone()),
        }
    }
    match command {
        Some(command) if !command.is_empty() => Ok(Plan { selectors, jobs, ssh_args, command }),
        Some(_) => Err(format!("--on needs a command after --\n{USAGE}")),
        None => Err(format!("put -- before the command\n{USAGE}")),
    }
}

/// The hosts the selectors name, without repeats. A name is taken as typed, even when it is not in
/// the host list. `hosts` and the environments in `cfg` answer `env:`.
fn select(selectors: &[String], cfg: &Config, hosts: &[HostEntry]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for sel in selectors {
        let found: Vec<String> = if let Some(name) = sel.strip_prefix("env:") {
            hosts.iter().filter(|h| cfg.env_of(&h.alias).is_some_and(|(n, _)| n.eq_ignore_ascii_case(name))).map(|h| h.alias.clone()).collect()
        } else {
            vec![sel.clone()]
        };
        if found.is_empty() {
            return Err(format!("no host matches {sel}"));
        }
        for h in found {
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    Ok(out)
}

/// The commands in a command line, split at `;`, `|`, `&` and a new line. The guard of an
/// environment looks at one command at a time, so `cd /tmp && rm -rf x` holds `rm -rf x`.
fn commands(line: &str) -> impl Iterator<Item = &str> {
    line.split([';', '|', '&', '\n']).map(str::trim).filter(|c| !c.is_empty())
}

/// The hosts that ask a question first, each with the label of its environment: a host of an
/// environment that confirms, or whose environment guards a command in this line.
fn flagged(cfg: &Config, hosts: &[String], command: &str) -> Vec<String> {
    hosts
        .iter()
        .filter_map(|h| {
            let key = crate::host_key(cfg, h);
            let (name, env) = cfg.env_of(&key)?;
            let guarded = env.guard_active()
                && commands(command).any(|c| env.guard.iter().any(|g| !g.trim().is_empty() && config::glob_match(g.trim(), c)));
            (cfg.confirm_label(&key).is_some() || guarded).then(|| format!("{h} ({})", env.label_for(name)))
        })
        .collect()
}

/// Asks once for the whole group. Without a terminal to ask on, it does not ask, as for a single
/// connection.
fn confirmed(flagged: &[String], total: usize, command: &str) -> bool {
    if flagged.is_empty() || !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return true;
    }
    eprint!("sx: run `{command}` on {total} hosts? These ask first: {}. (y/N) ", flagged.join(", "));
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Output from a server can hold escape codes. Show them as a replacement character, so that a host
/// cannot move the cursor or change the title of this terminal.
fn plain(line: &str) -> String {
    line.chars().map(|c| if c.is_control() && c != '\t' { '\u{fffd}' } else { c }).collect()
}

/// One line of output, with its host in front. The lock keeps lines of different hosts apart.
fn say(host: &str, width: usize, line: &str, stderr: bool) {
    static OUT: Mutex<()> = Mutex::new(());
    let _guard = OUT.lock().unwrap_or_else(|e| e.into_inner());
    let line = format!("{host:<width$} | {}", plain(line));
    // A closed pipe (`| head`) is an error to ignore here: `println!` would panic on it.
    let _ = if stderr { writeln!(std::io::stderr().lock(), "{line}") } else { writeln!(std::io::stdout().lock(), "{line}") };
}

/// Prints each line of `pipe` with its host in front, until the pipe ends. Bytes that are not text
/// are shown as a replacement character.
fn pump(pipe: impl Read, host: &str, width: usize, to_stderr: bool) {
    let mut reader = BufReader::new(pipe);
    let mut buf = Vec::new();
    while reader.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
        let text = String::from_utf8_lossy(&buf);
        say(host, width, text.trim_end_matches(['\n', '\r']), to_stderr);
        buf.clear();
    }
}

/// Runs ssh with no input and no terminal, and prints each line it writes. A password cannot be
/// typed for a group, so ssh must not ask: `BatchMode` makes it fail instead.
fn capture(args: &[String], host: &str, width: usize) -> SshOutcome {
    let mut args = args.to_vec();
    if let Some(at) = crate::host_index(&args) {
        args.splice(at..at, ["-o".to_string(), "BatchMode=yes".to_string()]);
    }
    let child = Command::new("ssh").args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            say(host, width, &format!("cannot run ssh: {e}"), true);
            return SshOutcome::Exited(127);
        }
    };
    let out = child.stdout.take();
    let err = child.stderr.take();
    std::thread::scope(|s| {
        if let Some(pipe) = out {
            s.spawn(move || pump(pipe, host, width, false));
        }
        if let Some(pipe) = err {
            s.spawn(move || pump(pipe, host, width, true));
        }
    });
    match child.wait() {
        Ok(status) => crate::outcome_of(status),
        Err(_) => SshOutcome::Exited(255),
    }
}

/// Runs the command on one host through the same steps as a single connection: the saved options,
/// the plugin arguments, the hooks and the history.
fn run_host(plan: &Plan, host: &str, width: usize) -> SshOutcome {
    let mut args = plan.ssh_args.clone();
    args.push(host.to_string());
    args.extend(plan.command.iter().cloned());
    match crate::saved_options(host, None) {
        Ok(Some(o)) => args = crate::with_options(args, &o),
        Ok(None) => {}
        Err(msg) => {
            say(host, width, &msg, true);
            return SshOutcome::Exited(2);
        }
    }
    let (args, enforced) = crate::with_plugin_args(args);
    crate::run_and_record_with(args, host, &enforced, None, |a| capture(a, host, width))
}

/// Runs `run` on every host, `jobs` at a time. The results are in the order of `hosts`. A host that
/// has no result did not run, for instance because its worker panicked.
fn run_all(jobs: usize, hosts: &[String], run: impl Fn(&str) -> SshOutcome + Sync) -> Vec<Option<SshOutcome>> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(vec![None; hosts.len()]);
    std::thread::scope(|s| {
        for _ in 0..jobs.min(hosts.len()) {
            s.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::SeqCst);
                    let Some(host) = hosts.get(at) else { break };
                    let outcome = run(host);
                    results.lock().unwrap_or_else(|e| e.into_inner())[at] = Some(outcome);
                }
            });
        }
    });
    results.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// The hosts that did not end with status 0, as `host: exit 3`.
fn failures(hosts: &[String], results: &[Option<SshOutcome>]) -> Vec<String> {
    hosts
        .iter()
        .zip(results)
        .filter(|(_, o)| **o != Some(SshOutcome::Exited(0)))
        .map(|(h, o)| match o {
            None => format!("{h}: did not run"),
            Some(SshOutcome::Interrupted) => format!("{h}: interrupted"),
            Some(SshOutcome::Blocked) => format!("{h}: refused by a plugin"),
            Some(SshOutcome::Exited(255)) => format!("{h}: could not connect"),
            Some(o) => format!("{h}: exit {}", o.code()),
        })
        .collect()
}

pub fn run(args: &[String]) -> ExitCode {
    let plan = match parse(args) {
        Ok(p) => p,
        Err(msg) => {
            log::error(msg);
            return ExitCode::from(2);
        }
    };
    let Some(dir) = config::config_dir() else {
        log::error("cannot find home directory");
        return ExitCode::FAILURE;
    };
    // A config that cannot be read must not pass for an empty one: the environments that ask first
    // would be gone, and the command would run on every host without a question.
    let mut cfg = match Config::load(&dir) {
        Ok(c) => c,
        Err(e) => {
            log::error(format!("cannot read the config, so sx cannot tell which hosts ask first: {e}"));
            return ExitCode::from(2);
        }
    };
    let list = if plan.selectors.iter().any(|s| s.starts_with("env:")) {
        let list = crate::plugin::hosts::load_with_plugins(config::home_dir().as_deref(), &cfg, &dir);
        cfg.enforce(&list);
        list
    } else {
        Vec::new()
    };
    let hosts = match select(&plan.selectors, &cfg, &list) {
        Ok(h) => h,
        Err(msg) => {
            log::error(msg);
            return ExitCode::from(2);
        }
    };
    let text = plan.command.join(" ");
    if !confirmed(&flagged(&cfg, &hosts, &text), hosts.len(), &text) {
        eprintln!("sx: cancelled");
        return ExitCode::FAILURE;
    }
    let width = hosts.iter().map(|h| h.chars().count()).max().unwrap_or(0);
    let results = run_all(plan.jobs, &hosts, |host| run_host(&plan, host, width));
    let failed = failures(&hosts, &results);
    if failed.is_empty() {
        log::ok_out(format!("ran on {} hosts, all ended with 0", hosts.len()));
        return ExitCode::SUCCESS;
    }
    log::warn(format!("{} of {} hosts did not end with 0:", failed.len(), hosts.len()));
    for line in failed {
        log::warn(format!("  {line}"));
    }
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests;
