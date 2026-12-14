use super::*;

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

fn host(alias: &str) -> HostEntry {
    HostEntry::new(alias, crate::ssh_config::Source::Config)
}

#[test]
fn the_command_is_everything_after_the_first_double_dash() {
    let p = parse(&words("web1,web2 -p 2222 --jobs 3 -- ls -l -- x")).unwrap();
    assert_eq!(p.selectors, ["web1", "web2"]);
    assert_eq!(p.jobs, 3);
    assert_eq!(p.ssh_args, ["-p", "2222"]);
    assert_eq!(p.command, ["ls", "-l", "--", "x"]);
    assert_eq!(parse(&words("web1 -- uptime")).unwrap().jobs, DEFAULT_JOBS);
    assert_eq!(parse(&words("web1 --jobs=2 -- uptime")).unwrap().jobs, 2);
}

#[test]
fn a_plan_needs_hosts_a_command_and_a_sane_job_count() {
    assert!(parse(&[]).is_err());
    assert!(parse(&words("-- uptime")).is_err(), "the hosts come first");
    assert!(parse(&words(",, -- uptime")).is_err());
    assert!(parse(&words("web1 uptime")).unwrap_err().contains("--"), "no double dash");
    assert!(parse(&words("web1 --")).is_err(), "no command");
    assert!(parse(&words("web1 --jobs 0 -- uptime")).is_err());
    assert!(parse(&words("web1 --jobs x -- uptime")).is_err());
    assert!(parse(&words("web1 --jobs")).is_err());
}

#[test]
fn selectors_name_hosts_by_name_and_environment_without_repeats() {
    let mut cfg = Config::default();
    cfg.envs.insert("prod".into(), config::Env::new("red", &[]));
    cfg.set_env("web1", Some("prod"));
    cfg.set_env("db1", Some("prod"));
    let list = [host("web1"), host("web2"), host("db1")];
    let sel = |s: &str| select(&words(s), &cfg, &list);
    assert_eq!(sel("other").unwrap(), ["other"], "a name is taken as typed");
    assert_eq!(sel("env:prod").unwrap(), ["web1", "db1"]);
    assert_eq!(sel("env:PROD").unwrap(), ["web1", "db1"], "ignoring case");
    assert_eq!(sel("web1 env:prod").unwrap(), ["web1", "db1"], "no host twice");
    assert!(sel("env:none").unwrap_err().contains("env:none"));
}

#[test]
fn hosts_of_a_confirming_or_guarding_environment_are_flagged() {
    let mut cfg = Config::default();
    let mut ask = config::Env::new("red", &[]);
    ask.label = "PROD".into();
    ask.features.push(config::FEATURE_CONFIRM.to_string());
    let mut guard = config::Env::new("yellow", &[]);
    guard.label = "STAGE".into();
    guard.features.push(config::FEATURE_GUARD.to_string());
    guard.guard = vec!["rm *".into()];
    cfg.envs.insert("prod".into(), ask);
    cfg.envs.insert("stage".into(), guard);
    cfg.set_env("web1", Some("prod"));
    cfg.set_env("web2", Some("stage"));
    let hosts = words("web1 web2 web3");
    assert_eq!(flagged(&cfg, &hosts, "uptime"), ["web1 (PROD)"]);
    assert_eq!(flagged(&cfg, &hosts, "rm -rf /tmp/x"), ["web1 (PROD)", "web2 (STAGE)"]);
    assert!(flagged(&cfg, &words("web3"), "rm -rf /").is_empty());
    assert_eq!(flagged(&cfg, &words("web2"), "cd /tmp && rm -rf x"), ["web2 (STAGE)"], "one command at a time");
    assert_eq!(flagged(&cfg, &words("web2"), "ls | wc -l; rm a"), ["web2 (STAGE)"]);
    assert!(flagged(&cfg, &words("web2"), "echo rm -rf x").is_empty(), "the guard matches a command, not a word");
}

#[test]
fn a_command_line_splits_into_commands() {
    assert_eq!(commands("cd /tmp && rm -rf x; ls | wc -l\nuptime").collect::<Vec<_>>(), ["cd /tmp", "rm -rf x", "ls", "wc -l", "uptime"]);
    assert_eq!(commands("  ").count(), 0);
}

#[test]
fn the_pool_gives_results_in_host_order_and_runs_at_most_jobs_at_a_time() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let hosts: Vec<String> = (0..9).map(|n| format!("h{n}")).collect();
    let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let results = run_all(3, &hosts, |h| {
        let running = now.fetch_add(1, Ordering::SeqCst) + 1;
        most.fetch_max(running, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(15));
        now.fetch_sub(1, Ordering::SeqCst);
        SshOutcome::Exited(h[1..].parse().unwrap())
    });
    let want: Vec<Option<SshOutcome>> = (0..9).map(|n| Some(SshOutcome::Exited(n))).collect();
    assert_eq!(results, want);
    assert!(most.load(Ordering::SeqCst) <= 3, "never more than --jobs at once");
    assert!(run_all(4, &[], |_| SshOutcome::Exited(0)).is_empty());
}

#[test]
fn escape_codes_in_output_are_not_passed_on() {
    assert_eq!(plain("a\u{1b}[31mred\u{7}\tx"), "a\u{fffd}[31mred\u{fffd}\tx");
    assert_eq!(plain("plain text"), "plain text");
}

#[test]
fn failures_name_the_hosts_that_did_not_end_with_zero() {
    let hosts = words("a b c d e");
    let results = [Some(SshOutcome::Exited(0)), Some(SshOutcome::Exited(3)), Some(SshOutcome::Exited(255)), Some(SshOutcome::Blocked), None];
    assert_eq!(failures(&hosts, &results), ["b: exit 3", "c: could not connect", "d: refused by a plugin", "e: did not run"]);
    assert_eq!(failures(&hosts[..1], &[Some(SshOutcome::Interrupted)]), ["a: interrupted"]);
    assert!(failures(&hosts[..1], &results[..1]).is_empty());
}
