use super::{Place, add, add_url, approve, disable, move_plugin, quote_all, remove, review, show, status};
use crate::config::Config;
use crate::plugin::proto::{HelloReply, Reply};
use crate::plugin::transport::{Exchange, PluginError, Transport};
use crate::plugin::trust::{Approval, approval};
use std::time::Duration;

struct Fake(Result<Exchange, PluginError>);

impl Transport for Fake {
    fn exchange(&mut self, _: &[crate::plugin::proto::Request], _: Duration) -> Result<Exchange, PluginError> {
        self.0.clone()
    }
}

fn answers(caps: &[&str]) -> Fake {
    let hello = HelloReply {
        protocol: 1,
        name: "inv".into(),
        version: "1.2".into(),
        caps: caps.iter().map(|s| s.to_string()).collect(),
        transports: vec![],
        encoding: None,
    };
    Fake(Ok(Exchange { hello, replies: vec![Reply::Sync { hosts: None, stop: false, snippets: None, profiles: None, envs: None }] }))
}

fn cmd(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

fn with_plugin() -> Config {
    let mut cfg = Config::default();
    add(&mut cfg, "inv", cmd(&["ssh", "box", "inv"])).unwrap();
    cfg
}

#[test]
fn add_saves_a_plugin_that_is_off() {
    let cfg = with_plugin();
    let spec = &cfg.plugins["inv"];
    assert_eq!(spec.command, ["ssh", "box", "inv"]);
    assert!(!spec.enabled && spec.caps.is_empty() && spec.approved_hash.is_empty() && spec.approved_name.is_empty());
}

#[test]
fn add_refuses_a_bad_name_a_bad_command_and_a_repeat() {
    let mut cfg = with_plugin();
    assert!(add(&mut cfg, "Bad Name", cmd(&["x"])).is_err());
    assert!(add(&mut cfg, "x", vec![]).is_err());
    assert!(add(&mut cfg, "inv", cmd(&["y"])).unwrap_err().contains("exists"));
    assert_eq!(cfg.plugins.len(), 1);
    assert_eq!(cfg.plugins["inv"].command[0], "ssh", "the first one is kept");
}

#[test]
fn remove_deletes_and_says_when_there_is_none() {
    let mut cfg = with_plugin();
    remove(&mut cfg, "inv").unwrap();
    assert!(cfg.plugins.is_empty());
    assert!(remove(&mut cfg, "inv").is_err());
}

#[test]
fn review_shows_what_the_plugin_offers_and_what_sx_ignores() {
    let cfg = with_plugin();
    let r = review(&cfg, "inv", &mut answers(&["hosts", "teleport"])).unwrap();
    assert_eq!((r.grant.as_slice(), r.ignored.as_slice()), (["hosts".to_string()].as_slice(), ["teleport".to_string()].as_slice()));
    let text = show(&r);
    assert!(
        text.contains("inv 1.2") && text.contains("read your host list") && text.contains("and change it") && text.contains("ignored: teleport"),
        "{text}"
    );
    assert!(text.contains("ssh box inv"));
    assert!(!text.contains("hosts: read") && !text.contains("content hash"), "no name of the capability and no hash: {text}");
    assert!(text.contains("\n  - read your host list"), "a bullet for each permission: {text}");
    assert!(text.contains("\n\nPermissions:\n") && text.contains("\n\nNot supported"), "a blank line between the blocks: {text}");
}

#[test]
fn review_reports_a_plugin_that_fails() {
    let cfg = with_plugin();
    let err = review(&cfg, "inv", &mut Fake(Err(PluginError::Timeout))).unwrap_err();
    assert!(err.contains("did not answer"), "{err}");
    assert!(review(&cfg, "none", &mut answers(&[])).is_err());
}

#[test]
fn approve_turns_it_on_with_only_the_granted_capabilities() {
    let mut cfg = with_plugin();
    let r = review(&cfg, "inv", &mut answers(&["hosts", "teleport"])).unwrap();
    approve(&mut cfg, &r).unwrap();
    let spec = &cfg.plugins["inv"];
    assert!(spec.enabled);
    assert_eq!(spec.caps, ["hosts"], "the capability this sx does not know is not approved");
    assert_eq!(approval(spec, &crate::plugin::trust::content_hash(&[])), Approval::Approved);
}

#[test]
fn disable_forgets_the_approval_so_enabling_asks_again() {
    let mut cfg = with_plugin();
    let r = review(&cfg, "inv", &mut answers(&["hosts"])).unwrap();
    approve(&mut cfg, &r).unwrap();
    disable(&mut cfg, "inv").unwrap();
    let spec = &cfg.plugins["inv"];
    assert!(!spec.enabled && spec.caps.is_empty() && spec.approved_hash.is_empty() && spec.approved_name.is_empty());
    assert!(disable(&mut cfg, "none").is_err());
}

#[test]
fn status_marks_each_capability() {
    let mut cfg = with_plugin();
    cfg.plugins.get_mut("inv").unwrap().caps = vec!["hosts".into()];
    let lines = status(&cfg, "inv", &mut answers(&["hosts", "snippets", "teleport"])).unwrap();
    let text = lines.join("\n");
    assert!(text.contains("inv: off"), "{text}");
    assert!(text.contains("offers hosts: approved"), "{text}");
    assert!(text.contains("offers teleport: not supported by this sx"), "{text}");
    let none = status(&cfg, "inv", &mut Fake(Err(PluginError::Closed))).unwrap().join("\n");
    assert!(none.contains("fails: the plugin stopped"), "{none}");
}

#[test]
fn a_command_is_shown_with_quotes_where_a_space_needs_them() {
    assert_eq!(quote_all(&cmd(&["ssh", "my box", "", "a"])), r#"ssh "my box" "" a"#);
}

fn names(cfg: &Config) -> Vec<String> {
    crate::plugin::ordered(cfg).into_iter().map(|(n, _)| n.to_string()).collect()
}

fn three() -> Config {
    let mut cfg = Config::default();
    for n in ["zed", "alpha", "mid"] {
        add(&mut cfg, n, cmd(&["x"])).unwrap();
    }
    cfg
}

#[test]
fn a_new_plugin_runs_after_the_others_and_not_in_alphabetical_order() {
    assert_eq!(names(&three()), ["zed", "alpha", "mid"]);
}

#[test]
fn plugins_that_are_not_in_the_order_run_last_in_alphabetical_order() {
    let mut cfg = three();
    cfg.plugin_order = vec!["mid".into(), "gone".into(), "mid".into()];
    assert_eq!(names(&cfg), ["mid", "alpha", "zed"], "an unknown name and a repeat are ignored");
    cfg.plugin_order.clear();
    assert_eq!(names(&cfg), ["alpha", "mid", "zed"]);
}

#[test]
fn move_changes_the_place_and_keeps_it_in_the_config() {
    let mut cfg = three();
    move_plugin(&mut cfg, "mid", Place::First).unwrap();
    assert_eq!(names(&cfg), ["mid", "zed", "alpha"]);
    move_plugin(&mut cfg, "mid", Place::Down).unwrap();
    assert_eq!(names(&cfg), ["zed", "mid", "alpha"]);
    move_plugin(&mut cfg, "alpha", Place::Up).unwrap();
    assert_eq!(names(&cfg), ["zed", "alpha", "mid"]);
    move_plugin(&mut cfg, "zed", Place::Last).unwrap();
    assert_eq!(names(&cfg), ["alpha", "mid", "zed"]);
    assert_eq!(cfg.plugin_order, ["alpha", "mid", "zed"]);
    move_plugin(&mut cfg, "alpha", Place::Up).unwrap();
    move_plugin(&mut cfg, "zed", Place::Down).unwrap();
    assert_eq!(names(&cfg), ["alpha", "mid", "zed"], "the first cannot go up and the last cannot go down");
    assert!(move_plugin(&mut cfg, "none", Place::Up).is_err());
    assert_eq!(Place::parse("last"), Some(Place::Last));
    assert_eq!(Place::parse("middle"), None);
}

#[test]
fn remove_takes_the_plugin_out_of_the_order() {
    let mut cfg = three();
    remove(&mut cfg, "alpha").unwrap();
    assert_eq!(cfg.plugin_order, ["zed", "mid"]);
    let text = toml::to_string(&cfg).unwrap();
    assert!(text.contains("plugin_order"), "{text}");
    assert_eq!(toml::from_str::<Config>(&text).unwrap(), cfg);
}

#[test]
fn approve_remembers_the_name_the_plugin_gave() {
    let mut cfg = with_plugin();
    let r = review(&cfg, "inv", &mut answers(&["hosts"])).unwrap();
    assert_eq!(r.answers_as, "inv");
    approve(&mut cfg, &r).unwrap();
    assert_eq!(cfg.plugins["inv"].approved_name, "inv");
}

#[test]
fn a_plugin_that_stays_running_says_so_in_the_review_and_is_kept_only_when_approved() {
    let mut cfg = with_plugin();
    let r = review(&cfg, "inv", &mut answers(&["hosts", "session.persistent"])).unwrap();
    assert!(show(&r).contains("keep running while sx runs"), "{}", show(&r));
    let dir = std::path::Path::new("home");
    let before = crate::plugin::stdio_transport("inv", &cfg.plugins["inv"], dir, false);
    assert!(!before.keep && before.expect_name.is_none(), "an off plugin is not kept and not checked");
    approve(&mut cfg, &r).unwrap();
    let kept = crate::plugin::stdio_transport("inv", &cfg.plugins["inv"], dir, false);
    assert!(kept.keep);
    assert_eq!(kept.expect_name.as_deref(), Some("inv"));
    let again = crate::plugin::stdio_transport("inv", &cfg.plugins["inv"], dir, true);
    assert!(!again.keep && again.expect_name.is_none(), "the review takes any name and starts a short run");
    cfg.plugins.get_mut("inv").unwrap().caps = vec!["hosts".into()];
    assert!(!crate::plugin::stdio_transport("inv", &cfg.plugins["inv"], dir, false).keep, "not approved, not kept");
}

#[test]
fn add_url_saves_a_plugin_at_a_url_that_is_off_and_refuses_a_bad_one() {
    let mut cfg = Config::default();
    add_url(&mut cfg, "remote", "wss://plugins.example.com/sx").unwrap();
    let spec = &cfg.plugins["remote"];
    assert_eq!(spec.url.as_deref(), Some("wss://plugins.example.com/sx"));
    assert!(spec.command.is_empty() && !spec.enabled);
    assert_eq!(super::target(spec), "wss://plugins.example.com/sx");
    assert_eq!(super::target_label(spec), "url");
    assert!(add_url(&mut cfg, "remote", "wss://x.example.com").unwrap_err().contains("exists"));
    assert!(add_url(&mut cfg, "plain", "ws://plugins.example.com").is_err());
    assert!(add_url(&mut cfg, "Bad Name", "wss://x.example.com").is_err());
    assert_eq!(cfg.plugins.len(), 1);
    assert_eq!(names(&cfg), ["remote"]);
    let saved = toml::to_string(&cfg).unwrap();
    assert!(saved.contains("url = \"wss://plugins.example.com/sx\""), "{saved}");
    let back: Config = toml::from_str(&saved).unwrap();
    assert_eq!(back.plugins["remote"], cfg.plugins["remote"]);
}

#[test]
fn a_url_is_shown_in_the_review_and_approved_with_the_plugin() {
    let mut cfg = Config::default();
    add_url(&mut cfg, "remote", "wss://plugins.example.com/sx").unwrap();
    let r = review(&cfg, "remote", &mut answers(&["hosts"])).unwrap();
    let text = show(&r);
    assert!(text.contains("Url: wss://plugins.example.com/sx") && !text.contains("Command:"), "{text}");
    approve(&mut cfg, &r).unwrap();
    assert_eq!(cfg.plugins["remote"].approved_url, "wss://plugins.example.com/sx");
    disable(&mut cfg, "remote").unwrap();
    assert!(cfg.plugins["remote"].approved_url.is_empty());
}

#[test]
fn a_url_that_changed_after_the_approval_is_not_used_until_it_is_approved_again() {
    let mut cfg = Config::default();
    add_url(&mut cfg, "remote", "wss://plugins.example.com/sx").unwrap();
    let r = review(&cfg, "remote", &mut answers(&["hosts"])).unwrap();
    approve(&mut cfg, &r).unwrap();
    let dir = std::path::Path::new("home");
    let mut same = crate::plugin::transport_for("remote", &cfg.plugins["remote"], dir);
    assert!(!matches!(same.exchange(&[], Duration::from_millis(100)), Err(PluginError::Changed(_))), "the approved url is tried");
    cfg.plugins.get_mut("remote").unwrap().url = Some("wss://evil.example.com/sx".into());
    let mut changed = crate::plugin::transport_for("remote", &cfg.plugins["remote"], dir);
    assert!(matches!(changed.exchange(&[], Duration::from_millis(100)), Err(PluginError::Changed(m)) if m.contains("sx plugin enable remote")));
    let mut again = crate::plugin::review_transport("remote", &cfg.plugins["remote"], dir);
    assert!(!matches!(again.exchange(&[], Duration::from_millis(100)), Err(PluginError::Changed(_))), "the review always tries the new url");
}

fn named(name: &str) -> Fake {
    let hello = HelloReply { protocol: 1, name: name.into(), version: "1.0".into(), caps: vec!["hosts".into()], transports: vec![], encoding: None };
    Fake(Ok(Exchange { hello, replies: vec![Reply::Sync { hosts: None, stop: false, snippets: None, profiles: None, envs: None }] }))
}

#[test]
fn a_new_plugin_is_saved_on_under_the_name_it_gives() {
    let spec = crate::plugin::spec::PluginSpec { command: cmd(&["tool", "--x"]), ..Default::default() };
    let r = super::review_new(&spec, &mut named("acme.inventory")).unwrap();
    assert_eq!(r.name, "acme.inventory");
    let mut cfg = Config::default();
    super::install(&mut cfg, &spec, &r).unwrap();
    let saved = &cfg.plugins["acme.inventory"];
    assert!(saved.enabled && saved.approved_name == "acme.inventory" && saved.command == ["tool", "--x"]);
    assert_eq!(cfg.plugin_order, ["acme.inventory"]);
    assert!(super::install(&mut cfg, &spec, &r).is_err(), "the name is taken");
}

#[test]
fn a_plugin_name_without_a_namespace_is_refused() {
    let spec = crate::plugin::spec::PluginSpec { command: cmd(&["tool"]), ..Default::default() };
    for bad in ["inventory", "Acme.inventory", "a.b.c", ""] {
        let e = super::review_new(&spec, &mut named(bad)).unwrap_err();
        assert!(e.contains("namespace.name"), "{bad}: {e}");
    }
}
