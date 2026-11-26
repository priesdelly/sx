use super::cmd::{add, approve, disable, quote_all, remove, review, show, status};
use super::proto::HelloReply;
use super::transport::{Exchange, PluginError, Transport};
use super::trust::{Approval, approval};
use crate::config::Config;
use std::time::Duration;

struct Fake(Result<Exchange, PluginError>);

impl Transport for Fake {
    fn exchange(&mut self, _: &[super::proto::Request], _: Duration) -> Result<Exchange, PluginError> {
        self.0.clone()
    }
}

fn answers(caps: &[&str]) -> Fake {
    let hello = HelloReply { protocol: 1, name: "inv".into(), version: "1.2".into(), caps: caps.iter().map(|s| s.to_string()).collect(), transports: vec![] };
    Fake(Ok(Exchange { hello, replies: vec![] }))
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
    assert!(!spec.enabled && spec.caps.is_empty() && spec.approved_hash.is_empty());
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
    assert!(text.contains("inv 1.2") && text.contains("it can: hosts") && text.contains("ignored: teleport"), "{text}");
    assert!(text.contains("ssh box inv"));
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
    assert_eq!(approval(spec, &super::trust::content_hash(&[])), Approval::Approved);
}

#[test]
fn disable_forgets_the_approval_so_enabling_asks_again() {
    let mut cfg = with_plugin();
    let r = review(&cfg, "inv", &mut answers(&["hosts"])).unwrap();
    approve(&mut cfg, &r).unwrap();
    disable(&mut cfg, "inv").unwrap();
    let spec = &cfg.plugins["inv"];
    assert!(!spec.enabled && spec.caps.is_empty() && spec.approved_hash.is_empty());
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
