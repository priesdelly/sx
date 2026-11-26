use std::time::Duration;

use super::hosts::{CAP, Fetched, MAX_HOSTS, PluginHosts, cached, fetch, forget, load_cache, merge, refresh, save_cache, valid};
use super::proto::{ErrorCode, HelloReply, HostItem, Reply, Request};
use super::spec::PluginSpec;
use super::tests::mock;
use super::transport::{Exchange, PluginError, Transport};
use crate::config::Config;
use crate::ssh_config::{HostEntry, Source};

struct Fake(Result<Exchange, PluginError>);

impl Transport for Fake {
    fn exchange(&mut self, _: &[Request], _: Duration) -> Result<Exchange, PluginError> {
        self.0.clone()
    }
}

fn gives(caps: &[&str], reply: Reply) -> Fake {
    let hello = HelloReply { protocol: 1, name: "p".into(), version: String::new(), caps: caps.iter().map(|s| s.to_string()).collect(), transports: vec![] };
    Fake(Ok(Exchange { hello, replies: vec![reply] }))
}

fn on() -> PluginSpec {
    PluginSpec { command: vec!["x".into()], enabled: true, caps: vec![CAP.into()], ..PluginSpec::default() }
}

fn item(alias: &str) -> HostItem {
    HostItem { alias: alias.into(), ..HostItem::default() }
}

fn entry(alias: &str, hostname: &str) -> HostEntry {
    HostEntry { alias: alias.into(), hostname: Some(hostname.into()), user: Some("me".into()), port: None, source: Source::Config, plugin_args: vec![] }
}

#[test]
fn a_host_that_could_pass_for_an_ssh_option_is_not_valid() {
    assert!(valid(&item("web1")) && valid(&item("root@web.example.com")) && valid(&item("db_1.eu-west")));
    for bad in ["", "-oProxyCommand=x", "a b", "a\nb", "a;b", "a$(x)", "a|b"] {
        assert!(!valid(&item(bad)), "{bad:?}");
    }
    let with = |f: fn(&mut HostItem)| {
        let mut i = item("web");
        f(&mut i);
        valid(&i)
    };
    assert!(!with(|i| i.hostname = Some("-x".into())) && !with(|i| i.hostname = Some("a b".into())));
    assert!(!with(|i| i.user = Some("-l".into())) && !with(|i| i.user = Some("a b".into())));
    assert!(!with(|i| i.port = Some(0)));
    assert!(with(|i| i.hostname = Some("10.0.0.1".into())) && with(|i| i.hostname = Some("[::1]".into())));
    assert!(with(|i| i.user = Some("deploy".into())) && with(|i| i.port = Some(2222)));
}

#[test]
fn fetch_gives_the_valid_hosts_and_counts_the_others() {
    let reply = Reply::Hosts { hosts: vec![item("web1"), item("-bad"), item("db1")] };
    let got = fetch(&on(), &mut gives(&[CAP], reply)).unwrap();
    assert_eq!(got.hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["web1", "db1"]);
    assert_eq!(got.dropped, 1);
}

#[test]
fn fetch_refuses_a_plugin_that_is_off_or_not_approved_for_hosts() {
    let reply = || Reply::Hosts { hosts: vec![item("web1")] };
    let off = PluginSpec { enabled: false, ..on() };
    assert!(fetch(&off, &mut gives(&[CAP], reply())).is_err());
    let no_cap = PluginSpec { caps: vec![], ..on() };
    assert!(fetch(&no_cap, &mut gives(&[CAP], reply())).is_err());
    assert!(fetch(&on(), &mut gives(&["snippets"], reply())).unwrap_err().contains("does not offer"));
}

#[test]
fn fetch_reports_an_error_reply_a_wrong_reply_a_failure_and_too_many_hosts() {
    let err = Reply::Error { code: ErrorCode::Internal, message: "down".into() };
    assert!(fetch(&on(), &mut gives(&[CAP], err)).unwrap_err().contains("down"));
    assert!(fetch(&on(), &mut gives(&[CAP], Reply::Hosts { hosts: vec![] })).unwrap().hosts.is_empty());
    let wrong = Reply::Hello(HelloReply { protocol: 1, name: "x".into(), version: String::new(), caps: vec![], transports: vec![] });
    assert!(fetch(&on(), &mut gives(&[CAP], wrong)).is_err());
    assert!(fetch(&on(), &mut Fake(Err(PluginError::Timeout))).unwrap_err().contains("in time"));
    let many = Reply::Hosts { hosts: (0..=MAX_HOSTS).map(|i| item(&format!("h{i}"))).collect() };
    assert!(fetch(&on(), &mut gives(&[CAP], many)).unwrap_err().contains("the most"));
}

#[test]
fn the_cache_keeps_the_last_answer_and_ignores_a_damaged_file() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(load_cache(tmp.path(), "inv").is_empty());
    let mut web = item("web1");
    web.hostname = Some("10.0.0.1".into());
    web.tags = vec!["prod".into()];
    save_cache(tmp.path(), "inv", &[web.clone(), item("-bad")]).unwrap();
    assert_eq!(load_cache(tmp.path(), "inv"), [web], "an invalid item in the file is dropped");
    std::fs::write(tmp.path().join("plugins/inv/hosts.json"), "{ not json").unwrap();
    assert!(load_cache(tmp.path(), "inv").is_empty());
    save_cache(tmp.path(), "inv", &[item("a")]).unwrap();
    forget(tmp.path(), "inv");
    assert!(load_cache(tmp.path(), "inv").is_empty());
}

#[test]
fn only_a_plugin_that_is_on_with_hosts_approved_is_read_from_the_cache() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["a", "b", "c"] {
        save_cache(tmp.path(), name, &[item(&format!("{name}1"))]).unwrap();
    }
    let mut cfg = Config::default();
    cfg.plugins.insert("a".into(), on());
    cfg.plugins.insert("b".into(), PluginSpec { enabled: false, ..on() });
    cfg.plugins.insert("c".into(), PluginSpec { caps: vec![], ..on() });
    let got = cached(&cfg, tmp.path());
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].plugin.as_str(), got[0].hosts[0].alias.as_str()), ("a", "a1"));
}

fn from(plugin: &str, hosts: Vec<HostItem>) -> PluginHosts {
    PluginHosts { plugin: plugin.into(), hosts }
}

#[test]
fn a_new_alias_is_added_with_the_plugin_as_its_source_and_the_args_for_ssh() {
    let mut web = item("web1");
    web.hostname = Some("10.0.0.1".into());
    web.user = Some("deploy".into());
    web.port = Some(2222);
    let list = merge(vec![entry("alpha", "1.1.1.1")], &[from("inv", vec![web])]);
    assert_eq!(list.len(), 2);
    let h = &list[1];
    assert_eq!((h.alias.as_str(), h.source.label(), h.port.as_deref()), ("web1", "inv", Some("2222")));
    assert_eq!(h.plugin_args, ["-o", "HostName=10.0.0.1", "-l", "deploy", "-p", "2222"]);
    assert!(list[0].plugin_args.is_empty());
}

#[test]
fn an_alias_that_exists_is_not_replaced() {
    let mut same = item("alpha");
    same.hostname = Some("9.9.9.9".into());
    let list = merge(vec![entry("alpha", "1.1.1.1")], &[from("one", vec![same.clone()]), from("two", vec![same])]);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].hostname.as_deref(), Some("1.1.1.1"));
    assert_eq!(list[0].source, Source::Config);
    let two = merge(vec![], &[from("one", vec![item("x")]), from("two", vec![item("x")])]);
    assert_eq!((two.len(), two[0].source.label()), (1, "one"), "the first plugin keeps it");
}

#[test]
fn a_patch_changes_only_the_fields_it_has() {
    let mut patch = item("alpha");
    patch.patch = true;
    patch.hostname = Some("2.2.2.2".into());
    let list = merge(vec![entry("alpha", "1.1.1.1")], &[from("inv", vec![patch])]);
    let h = &list[0];
    assert_eq!((h.hostname.as_deref(), h.user.as_deref()), (Some("2.2.2.2"), Some("me")));
    assert_eq!(h.plugin_args, ["-o", "HostName=2.2.2.2"], "ssh gets only what the plugin changed");
    assert_eq!(h.source, Source::Config);
}

#[test]
fn the_newest_patch_wins_in_the_ssh_arguments() {
    let patch = |plugin: &str, name: &str| {
        let mut p = item("alpha");
        p.patch = true;
        p.hostname = Some(name.into());
        from(plugin, vec![p])
    };
    let list = merge(vec![entry("alpha", "1.1.1.1")], &[patch("a", "2.2.2.2"), patch("b", "3.3.3.3")]);
    assert_eq!(list[0].hostname.as_deref(), Some("3.3.3.3"));
    assert_eq!(list[0].plugin_args[..2], ["-o", "HostName=3.3.3.3"], "ssh keeps the first value");
}

#[test]
fn hidden_takes_a_host_out_and_a_patch_for_a_missing_host_does_nothing() {
    let mut hide = item("alpha");
    hide.patch = true;
    hide.hidden = true;
    let mut lost = item("ghost");
    lost.patch = true;
    lost.hostname = Some("x".into());
    let mut not_added = item("new");
    not_added.hidden = true;
    let list = merge(vec![entry("alpha", "1.1.1.1"), entry("beta", "2.2.2.2")], &[from("inv", vec![hide, lost, not_added])]);
    assert_eq!(list.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["beta"]);
}

#[test]
fn a_refresh_with_a_real_plugin_saves_the_hosts() {
    let tmp = tempfile::tempdir().unwrap();
    let got = refresh(tmp.path(), "mock", &on(), &mut mock("ok")).unwrap();
    assert_eq!(got, Fetched { hosts: load_cache(tmp.path(), "mock"), dropped: 0 });
    let aliases: Vec<_> = got.hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(aliases, ["web1", "db1"]);
    assert_eq!(got.hosts[0].port, Some(2222));
}

#[test]
fn a_failed_refresh_keeps_the_last_answer() {
    let tmp = tempfile::tempdir().unwrap();
    save_cache(tmp.path(), "mock", &[item("old")]).unwrap();
    for mode in ["crash", "hosts_error", "bad_json", "slow"] {
        let mut spec = on();
        spec.timeout_ms = Some(500);
        assert!(refresh(tmp.path(), "mock", &spec, &mut mock(mode)).is_err(), "{mode}");
        assert_eq!(load_cache(tmp.path(), "mock")[0].alias, "old", "{mode}");
    }
}
