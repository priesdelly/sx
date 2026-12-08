use std::time::Duration;

use super::{AFTER_CAP, BEFORE_CAP, Target, Verdict, after_with, before_with, check_ssh_args, target_for};
use crate::plugin::proto::{ErrorCode, HelloReply, HookAction, Reply, Request};
use crate::plugin::spec::PluginSpec;
use crate::plugin::tests::mock;
use crate::plugin::transport::{Exchange, PluginError, Transport};

/// A plugin that answers every request the same way, and keeps what it was asked.
struct Fixed {
    caps: Vec<String>,
    answer: Result<Reply, PluginError>,
    asked: std::rc::Rc<std::cell::RefCell<Vec<Request>>>,
}

impl Transport for Fixed {
    fn exchange(&mut self, requests: &[Request], _: Duration) -> Result<Exchange, PluginError> {
        self.asked.borrow_mut().extend(requests.iter().cloned());
        let hello = HelloReply { protocol: 1, name: "p".into(), version: String::new(), caps: self.caps.clone(), transports: vec![], encoding: None };
        self.answer.clone().map(|r| Exchange { hello, replies: vec![r] })
    }
}

fn fixed(answer: Result<Reply, PluginError>) -> Fixed {
    Fixed { caps: vec![BEFORE_CAP.into(), AFTER_CAP.into()], answer, asked: Default::default() }
}

fn allow(args: &[&str]) -> Reply {
    Reply::BeforeConnect { action: HookAction::Allow, reason: String::new(), ssh_args: args.iter().map(|a| a.to_string()).collect(), profile: None, env: None, snippets: vec![] }
}

fn block(reason: &str) -> Reply {
    Reply::BeforeConnect { action: HookAction::Block, reason: reason.into(), ssh_args: vec![], profile: None, env: None, snippets: vec![] }
}

fn on(cap: &str) -> PluginSpec {
    PluginSpec { command: vec!["x".into()], enabled: true, caps: vec![cap.into()], ..PluginSpec::default() }
}

fn target() -> Target {
    Target { host: "web1".into(), hostname: Some("10.0.0.1".into()), user: Some("deploy".into()), port: Some(22), env: Some("live".into()), source: Some("config".into()) }
}

/// Asks the plugins with the given answers, in order.
fn ask(answers: Vec<(&str, Fixed)>) -> super::Before {
    let list: Vec<(String, PluginSpec)> = answers.iter().map(|(n, _)| (n.to_string(), on(BEFORE_CAP))).collect();
    let mut slots: Vec<(String, Option<Fixed>)> = answers.into_iter().map(|(n, f)| (n.to_string(), Some(f))).collect();
    before_with(&list, &target(), &mut |name, _| Box::new(slots.iter_mut().find(|(n, _)| n == name).unwrap().1.take().unwrap()))
}

#[test]
fn a_plugin_that_allows_leaves_the_connection_alone() {
    let got = ask(vec![("a", fixed(Ok(allow(&[]))))]);
    assert_eq!(got.verdict, Verdict::Allow);
    assert!(got.ssh_args.is_empty() && got.warnings.is_empty());
}

#[test]
fn the_plugin_gets_the_target_host_and_nothing_else() {
    let f = fixed(Ok(allow(&[])));
    let asked = f.asked.clone();
    ask(vec![("a", f)]);
    let asked = asked.borrow();
    let Request::BeforeConnect { host, hostname, user, port, env, source } = &asked[0] else { panic!("{asked:?}") };
    assert_eq!((host.as_str(), hostname.as_deref(), user.as_deref(), *port), ("web1", Some("10.0.0.1"), Some("deploy"), Some(22)));
    assert_eq!((env.as_deref(), source.as_deref()), (Some("live"), Some("config")));
    let line = crate::plugin::proto::encode(2, &asked[0]);
    assert!(!line.contains("args"), "{line}");
}

#[test]
fn the_first_block_ends_the_run_and_the_later_plugins_are_not_asked() {
    let later = fixed(Ok(allow(&[])));
    let asked = later.asked.clone();
    let got = ask(vec![("a", fixed(Ok(allow(&["-p", "2200"])))), ("b", fixed(Ok(block("frozen\x1b[31m")))), ("c", later)]);
    assert_eq!(got.verdict, Verdict::Block { plugin: "b".into(), reason: "frozen[31m".into() });
    assert!(asked.borrow().is_empty());
}

#[test]
fn a_block_with_no_reason_still_says_something() {
    let got = ask(vec![("a", fixed(Ok(block("  "))))]);
    assert!(matches!(got.verdict, Verdict::Block { reason, .. } if reason == "refused by the plugin"));
}

#[test]
fn a_plugin_that_fails_never_blocks_the_connection() {
    let errors = [
        Err(PluginError::Timeout),
        Err(PluginError::Closed),
        Ok(Reply::Error { code: ErrorCode::Internal, message: "down".into() }),
        Ok(Reply::Sync { hosts: Some(vec![]), stop: false, snippets: None, profiles: None, envs: None }),
    ];
    for e in errors {
        let got = ask(vec![("a", fixed(e.clone())), ("b", fixed(Ok(allow(&["-p", "2200"]))))]);
        assert_eq!(got.verdict, Verdict::Allow, "{e:?}");
        assert_eq!(got.warnings.len(), 1, "{e:?}");
        assert!(got.warnings[0].starts_with("a: "), "{:?}", got.warnings);
        assert_eq!(got.ssh_args, ["-p", "2200"], "the next plugin still runs");
    }
}

#[test]
fn a_plugin_that_did_not_declare_the_hook_is_not_used() {
    let mut f = fixed(Ok(block("no")));
    f.caps = vec!["hosts".into()];
    let got = ask(vec![("a", f)]);
    assert_eq!(got.verdict, Verdict::Allow);
    assert!(got.warnings[0].contains("does not offer"), "{:?}", got.warnings);
}

#[test]
fn a_hook_sets_the_profile_the_environment_and_its_own_snippets() {
    let set = |profile: Option<&str>, env: Option<&str>, snippets: &[&str]| Reply::BeforeConnect {
        action: HookAction::Allow,
        reason: String::new(),
        ssh_args: vec![],
        profile: profile.map(String::from),
        env: env.map(String::from),
        snippets: snippets.iter().map(|s| s.to_string()).collect(),
    };
    let got = ask(vec![
        ("a", fixed(Ok(set(Some("a/lean"), Some("prod"), &["a/no-history", "b/other", "mine"])))),
        ("b", fixed(Ok(set(None, Some("a/live"), &["b/more", "a/no-history"])))),
    ]);
    assert_eq!(got.profile.as_deref(), Some("a/lean"));
    assert_eq!(got.env.as_deref(), Some("a/live"), "the last plugin that sets one wins");
    assert_eq!(got.snippets, ["a/no-history", "b/more"], "only the snippets of the plugin itself, each once");
}

#[test]
fn the_ssh_arguments_of_the_plugins_add_up_when_they_are_allowed() {
    let got = ask(vec![("a", fixed(Ok(allow(&["-o", "ServerAliveInterval=30"])))), ("b", fixed(Ok(allow(&["-J", "jump.example.com", "-oCompression=yes"]))))]);
    assert_eq!(got.ssh_args, ["-o", "ServerAliveInterval=30", "-J", "jump.example.com", "-oCompression=yes"]);
}

#[test]
fn ssh_arguments_that_run_a_program_or_belong_to_sx_are_refused() {
    let words = |s: &[&str]| s.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    for bad in [
        &["-o", "ProxyCommand=nc %h %p"][..],
        &["-oProxyCommand=x"],
        &["-o", "proxycommand x"],
        &["-o", "LocalCommand=x"],
        &["-o", "PermitLocalCommand=yes"],
        &["-o", "RemoteCommand=x"],
        &["-o", "KnownHostsCommand=x"],
        &["-o", "SetEnv=A=1"],
        &["-o", "SendEnv=A"],
        &["-o", "Include=/etc/x"],
        &["-o", "NoEqualsSign"],
        &["-o"],
        &["-J"],
        &["-F", "/tmp/config"],
        &["-X"],
        &["-t"],
        &["host"],
        &["--", "id"],
        &["-p", "22\n-o ProxyCommand=x"],
    ] {
        assert!(check_ssh_args(&words(bad)).is_err(), "{bad:?}");
    }
    for good in [&["-o", "ServerAliveInterval=30"][..], &["-oCompression=yes"], &["-i", "~/.ssh/id_x"], &["-L", "8080:localhost:80"], &["-p", "2200", "-l", "deploy"]] {
        assert!(check_ssh_args(&words(good)).is_ok(), "{good:?}");
    }
}

#[test]
fn bad_ssh_arguments_are_left_out_and_the_plugin_is_named() {
    let got = ask(vec![("a", fixed(Ok(allow(&["-o", "ProxyCommand=x"])))), ("b", fixed(Ok(allow(&["-p", "2200"]))))]);
    assert_eq!(got.verdict, Verdict::Allow);
    assert_eq!(got.ssh_args, ["-p", "2200"]);
    assert!(got.warnings[0].starts_with("a: ") && got.warnings[0].contains("ProxyCommand"), "{:?}", got.warnings);
}

#[test]
fn after_disconnect_goes_to_each_plugin_and_a_failure_is_only_a_warning() {
    let a = fixed(Ok(Reply::AfterDisconnect {}));
    let asked = a.asked.clone();
    let list = vec![("a".to_string(), on(AFTER_CAP)), ("b".to_string(), on(AFTER_CAP))];
    let mut slots = [("a", Some(a)), ("b", Some(fixed(Err(PluginError::Timeout))))];
    let warnings = after_with(&list, &target(), 255, 1500, &mut |name, _| Box::new(slots.iter_mut().find(|(n, _)| *n == name).unwrap().1.take().unwrap()));
    assert_eq!(asked.borrow()[0], Request::AfterDisconnect { host: "web1".into(), exit_code: 255, duration_ms: 1500 });
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].starts_with("b: "));
}

#[test]
fn a_real_process_can_block_and_can_add_arguments() {
    let list = vec![("m".to_string(), on(BEFORE_CAP))];
    let run = |mode: &str| before_with(&list, &target(), &mut |_, _| Box::new(mock(mode)));
    assert_eq!(run("hook_block").verdict, Verdict::Block { plugin: "m".into(), reason: "host web1 is frozen".into() });
    let got = run("hook_args");
    assert_eq!((got.verdict, got.ssh_args), (Verdict::Allow, ["-o", "ServerAliveInterval=30", "-J", "jump"].map(String::from).to_vec()));
    let got = run("hook_bad_args");
    assert!(got.ssh_args.is_empty() && got.warnings.len() == 1, "{got:?}");
    let got = run("hook_error");
    assert_eq!(got.verdict, Verdict::Allow);
    assert!(got.warnings[0].contains("no hook"), "{:?}", got.warnings);
    assert!(after_with(&[("m".to_string(), on(AFTER_CAP))], &target(), 0, 5, &mut |_, _| Box::new(mock("default"))).is_empty());
}

#[test]
fn the_target_has_what_sx_knows_about_the_host() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".ssh")).unwrap();
    std::fs::write(home.path().join(".ssh/config"), "Host web1
  HostName 10.0.0.1
  User deploy
  Port 2200
").unwrap();
    let mut cfg = crate::config::Config::default();
    let at = |cfg: &crate::config::Config, typed: &str| target_for(cfg, dir.path(), Some(home.path()), typed);
    let t = at(&cfg, "web1");
    assert_eq!((t.host.as_str(), t.hostname.as_deref(), t.user.as_deref(), t.port), ("web1", Some("10.0.0.1"), Some("deploy"), Some(2200)));
    assert_eq!((t.env, t.source.as_deref()), (None, Some("config")));
    assert_eq!(at(&cfg, "root@web1").user.as_deref(), Some("root"), "the typed user wins");
    cfg.hosts.entry("web1".into()).or_default().env = Some("live".into());
    cfg.hosts.get_mut("web1").unwrap().port = "2300".into();
    cfg.envs.insert("live".into(), crate::config::Env::new("red", &[]));
    let t = at(&cfg, "web1");
    assert_eq!((t.env.as_deref(), t.port), (Some("live"), Some(2300)), "the saved options of the host win");
    let t = at(&cfg, "elsewhere");
    assert_eq!((t.host.as_str(), t.hostname, t.source), ("elsewhere", None, None));
}
