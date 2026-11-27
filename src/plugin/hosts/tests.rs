use std::time::Duration;

use super::{
    CAP, Delta, MAX_HOSTS, MAX_TAG, MAX_TAGS, MAX_VALUE, active, apply, clean_info, diff, fetch, forget, interpret, load_delta, load_with_plugins, refresh_with, run_chain_with, save_delta, to_item, valid,
};
use crate::plugin::proto::{ErrorCode, HelloReply, HostItem, Reply, Request};
use crate::plugin::spec::PluginSpec;
use crate::plugin::tests::mock;
use crate::plugin::transport::{Exchange, PluginError, Transport};
use crate::config::Config;
use crate::ssh_config::{HostEntry, Source};

type Work = Box<dyn FnMut(Vec<HostItem>) -> (Vec<HostItem>, bool)>;

/// A plugin that is a function: it gets the list and makes the list it wants.
struct Script {
    work: Work,
    fails: Option<PluginError>,
    stderr: String,
}

impl Transport for Script {
    fn exchange(&mut self, requests: &[Request], _: Duration) -> Result<Exchange, PluginError> {
        if let Some(e) = &self.fails {
            return Err(e.clone());
        }
        let Request::Hosts { hosts } = &requests[0] else { panic!("not a hosts request") };
        let (hosts, stop) = (self.work)(hosts.clone());
        let hello = HelloReply { protocol: 1, name: "p".into(), version: String::new(), caps: vec![CAP.into()], transports: vec![], encoding: None };
        Ok(Exchange { hello, replies: vec![Reply::Hosts { hosts, stop }] })
    }

    fn stderr(&self) -> &str {
        &self.stderr
    }
}

fn script(work: impl FnMut(Vec<HostItem>) -> (Vec<HostItem>, bool) + 'static) -> Script {
    Script { work: Box::new(work), fails: None, stderr: String::new() }
}

fn broken(e: PluginError) -> Script {
    Script { work: Box::new(|h| (h, false)), fails: Some(e), stderr: String::new() }
}

fn on() -> PluginSpec {
    PluginSpec { command: vec!["x".into()], enabled: true, caps: vec![CAP.into()], ..PluginSpec::default() }
}

fn item(alias: &str) -> HostItem {
    HostItem { alias: alias.into(), ..HostItem::default() }
}

fn entry(alias: &str, hostname: &str) -> HostEntry {
    HostEntry { alias: alias.into(), hostname: Some(hostname.into()), user: Some("me".into()), port: None, source: Source::Config, plugin_args: vec![], info: Default::default() }
}

fn aliases(list: &[HostEntry]) -> Vec<&str> {
    list.iter().map(|h| h.alias.as_str()).collect()
}

fn base() -> Vec<HostEntry> {
    vec![entry("alpha", "1.1.1.1"), entry("beta", "2.2.2.2"), entry("gamma", "3.3.3.3")]
}

/// Runs the chain of these plugins, each given by its name and what it does.
fn chain(plugins: Vec<(&str, Script)>, base: &[HostEntry]) -> (Delta, super::Refreshed) {
    let list: Vec<(String, PluginSpec)> = plugins.iter().map(|(n, _)| (n.to_string(), on())).collect();
    let mut scripts: Vec<(String, Option<Script>)> = plugins.into_iter().map(|(n, s)| (n.to_string(), Some(s))).collect();
    run_chain_with(&list, base, &mut |name, _| {
        let slot = scripts.iter_mut().find(|(n, _)| n == name).unwrap();
        Box::new(slot.1.take().unwrap())
    })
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
fn sx_sends_every_host_with_its_source() {
    let mut b = base();
    b[1].port = Some("2222".into());
    b[2].source = Source::KnownHosts;
    let items: Vec<HostItem> = b.iter().map(to_item).collect();
    assert_eq!(items[0].source.as_deref(), Some("config"));
    assert_eq!(items[1].port, Some(2222));
    assert_eq!(items[2].source.as_deref(), Some("known_hosts"));
}

#[test]
fn fetch_sends_the_list_and_gives_the_valid_hosts() {
    let mut p = script(|input| {
        assert_eq!(input.len(), 2);
        (vec![item("web1"), item("-bad"), item("db1"), item("web1")], false)
    });
    let input = vec![item("a"), item("b")];
    let got = fetch(&on(), &mut p, &input).unwrap();
    assert_eq!(got.hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["web1", "db1"]);
    assert_eq!((got.dropped, got.stop), (2, false), "one that is not valid and one that came twice");
}

#[test]
fn fetch_refuses_a_plugin_that_is_off_or_not_approved_for_hosts() {
    let off = PluginSpec { enabled: false, ..on() };
    assert!(fetch(&off, &mut script(|h| (h, false)), &[]).is_err());
    let no_cap = PluginSpec { caps: vec![], ..on() };
    assert!(fetch(&no_cap, &mut script(|h| (h, false)), &[]).is_err());
}

#[test]
fn fetch_reports_an_error_a_failure_and_too_many_hosts() {
    let hello = |caps: &[&str]| HelloReply { protocol: 1, name: "p".into(), version: String::new(), caps: caps.iter().map(|s| s.to_string()).collect(), transports: vec![], encoding: None };
    struct One(Exchange);
    impl Transport for One {
        fn exchange(&mut self, _: &[Request], _: Duration) -> Result<Exchange, PluginError> {
            Ok(self.0.clone())
        }
    }
    let err = Reply::Error { code: ErrorCode::Internal, message: "down".into() };
    let got = fetch(&on(), &mut One(Exchange { hello: hello(&[CAP]), replies: vec![err] }), &[]).unwrap_err();
    assert!(got.contains("down"), "{got}");
    let other = Exchange { hello: hello(&["snippets"]), replies: vec![Reply::Hosts { hosts: vec![], stop: false }] };
    assert!(fetch(&on(), &mut One(other), &[]).unwrap_err().contains("does not offer"));
    let wrong = Exchange { hello: hello(&[CAP]), replies: vec![Reply::Hello(hello(&[]))] };
    assert!(fetch(&on(), &mut One(wrong), &[]).is_err());
    assert!(fetch(&on(), &mut broken(PluginError::Timeout), &[]).unwrap_err().contains("in time"));
    let many = Reply::Hosts { hosts: (0..=MAX_HOSTS).map(|i| item(&format!("h{i}"))).collect(), stop: false };
    let big = Exchange { hello: hello(&[CAP]), replies: vec![many] };
    assert!(fetch(&on(), &mut One(big), &[]).unwrap_err().contains("the most"));
}

#[test]
fn a_plugin_that_echoes_the_list_changes_nothing() {
    let (delta, r) = chain(vec![("echo", script(|h| (h, false)))], &base());
    assert!(delta.is_empty(), "{delta:?}");
    assert!(r.all_ok() && r.stopped_by.is_none());
}

#[test]
fn a_plugin_can_add_remove_change_and_reorder() {
    let p = script(|mut h| {
        h.retain(|x| x.alias != "beta");
        h.reverse();
        h[0].user = Some("root".into());
        h.push(HostItem { hostname: Some("10.0.0.1".into()), port: Some(2222), ..item("web1") });
        (h, false)
    });
    let (delta, r) = chain(vec![("inv", p)], &base());
    assert_eq!(r.results[0].1.as_ref().unwrap().hosts, 3);
    assert_eq!(delta.removed, ["beta"]);
    assert_eq!(delta.changed.len(), 1);
    assert_eq!((delta.changed[0].alias.as_str(), delta.changed[0].user.as_deref()), ("gamma", Some("root")));
    assert!(delta.changed[0].hostname.is_none(), "only the fields that changed");
    assert_eq!((delta.added[0].plugin.as_str(), delta.added[0].item.alias.as_str()), ("inv", "web1"));
    let list = apply(base(), &delta);
    assert_eq!(aliases(&list), ["alpha", "gamma", "web1"]);
    assert_eq!(list[1].user.as_deref(), Some("root"));
    assert_eq!(list[1].plugin_args, ["-l", "root"], "ssh gets only what the plugin changed");
    assert_eq!(list[2].source.label(), "inv");
    assert_eq!(list[2].plugin_args, ["-o", "HostName=10.0.0.1", "-p", "2222"]);
    assert!(list[0].plugin_args.is_empty());
}

#[test]
fn a_field_that_the_plugin_leaves_out_keeps_its_value() {
    let p = script(|h| (h.into_iter().map(|x| HostItem { alias: x.alias, ..HostItem::default() }).collect(), false));
    let (delta, _) = chain(vec![("bare", p)], &base());
    assert!(delta.is_empty());
    let one = interpret(&base(), &[item("alpha")], "x");
    assert_eq!((one[0].hostname.as_deref(), one[0].user.as_deref()), (Some("1.1.1.1"), Some("me")));
    assert_eq!(one[0].source, Source::Config);
}

#[test]
fn the_plugins_run_one_after_the_other_and_each_gets_what_the_one_before_made() {
    let first = script(|mut h| {
        h.push(item("from-first"));
        (h, false)
    });
    let second = script(|mut h| {
        assert!(h.iter().any(|x| x.alias == "from-first"), "the second plugin sees the host of the first");
        assert_eq!(h.iter().find(|x| x.alias == "from-first").unwrap().source.as_deref(), Some("first"));
        h.retain(|x| x.alias != "from-first");
        h.push(item("from-second"));
        (h, false)
    });
    let (delta, r) = chain(vec![("first", first), ("second", second)], &base());
    assert_eq!(r.results.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["first", "second"]);
    assert_eq!(delta.added.len(), 1);
    assert_eq!((delta.added[0].plugin.as_str(), delta.added[0].item.alias.as_str()), ("second", "from-second"));
}

#[test]
fn a_plugin_can_stop_the_chain() {
    let stopper = script(|mut h| {
        h.truncate(1);
        (h, true)
    });
    let never = script(|_| panic!("a plugin after the one that stopped the chain must not run"));
    let (delta, r) = chain(vec![("one", script(|h| (h, false))), ("stopper", stopper), ("never", never)], &base());
    assert_eq!(r.stopped_by.as_deref(), Some("stopper"));
    assert_eq!(r.results.len(), 2);
    assert_eq!(delta.removed, ["beta", "gamma"]);
    assert_eq!(delta.stopped_by.as_deref(), Some("stopper"));
}

#[test]
fn a_plugin_that_fails_is_skipped_and_the_chain_goes_on() {
    let mut bad = broken(PluginError::Closed);
    bad.stderr = "\n  the token has expired\nmore".into();
    let good = script(|mut h| {
        h.push(item("web1"));
        (h, false)
    });
    let (delta, r) = chain(vec![("bad", bad), ("good", good)], &base());
    let Err(e) = &r.results[0].1 else { panic!("{:?}", r.results) };
    assert!(e.contains("stopped before") && e.contains("stderr: the token has expired"), "{e}");
    assert!(r.results[1].1.is_ok() && !r.all_ok());
    assert_eq!(delta.added.len(), 1);
}

#[test]
fn an_empty_answer_removes_every_host() {
    let (delta, _) = chain(vec![("clear", script(|_| (vec![], false)))], &base());
    assert_eq!(delta.removed, ["alpha", "beta", "gamma"]);
    assert!(apply(base(), &delta).is_empty());
}

#[test]
fn a_change_is_applied_to_a_list_that_changed_since_the_refresh() {
    let p = script(|mut h| {
        h.retain(|x| x.alias != "beta");
        h[0].hostname = Some("9.9.9.9".into());
        h.push(item("web1"));
        (h, false)
    });
    let (delta, _) = chain(vec![("inv", p)], &base());
    // ssh config now has a new host, has lost alpha and has gained a web1 of its own.
    let now = vec![entry("beta", "2.2.2.2"), entry("delta", "4.4.4.4"), entry("web1", "5.5.5.5")];
    let list = apply(now, &delta);
    assert_eq!(aliases(&list), ["delta", "web1"], "beta stays removed, a change to the lost alpha is ignored");
    assert_eq!(list[1].hostname.as_deref(), Some("5.5.5.5"), "a host that exists is not replaced by an added one");
    assert_eq!(list[1].source, Source::Config);
}

#[test]
fn the_saved_file_keeps_the_changes_and_ignores_a_damaged_file() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(load_delta(tmp.path()).is_empty());
    let p = script(|mut h| {
        h.truncate(1);
        h.push(HostItem { hostname: Some("10.0.0.1".into()), ..item("web1") });
        (h, true)
    });
    let (delta, _) = chain(vec![("inv", p)], &base());
    save_delta(tmp.path(), &delta).unwrap();
    assert_eq!(load_delta(tmp.path()), delta);
    std::fs::write(tmp.path().join("plugins/hosts.json"), "{ not json").unwrap();
    assert!(load_delta(tmp.path()).is_empty());
    save_delta(tmp.path(), &delta).unwrap();
    forget(tmp.path());
    assert!(load_delta(tmp.path()).is_empty());
}

#[test]
fn an_item_in_the_saved_file_that_is_not_valid_is_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let mut d = Delta::default();
    d.changed.push(item("-oProxyCommand=x"));
    d.changed.push(item("ok"));
    d.removed.push("gone".into());
    save_delta(tmp.path(), &d).unwrap();
    let got = load_delta(tmp.path());
    assert_eq!((got.changed.len(), got.removed.len()), (1, 1));
}

#[test]
fn diff_and_apply_give_back_the_list_the_plugins_made() {
    let made = {
        let mut m = base();
        m.remove(0);
        m[0].port = Some("2200".into());
        m.push(HostEntry { source: Source::Plugin("inv".into()), ..entry("web1", "10.0.0.1") });
        m
    };
    let delta = diff(&base(), &made);
    let back = apply(base(), &delta);
    assert_eq!(aliases(&back), ["beta", "gamma", "web1"]);
    assert_eq!(back[0].port.as_deref(), Some("2200"));
}

#[test]
fn only_the_plugins_that_are_on_with_hosts_approved_run_and_in_the_set_order() {
    let mut cfg = Config::default();
    for n in ["a", "b", "c", "d"] {
        cfg.plugins.insert(n.into(), on());
    }
    cfg.plugins.get_mut("b").unwrap().enabled = false;
    cfg.plugins.get_mut("c").unwrap().caps.clear();
    cfg.plugin_order = vec!["d".into(), "a".into()];
    assert_eq!(active(&cfg).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["d", "a"]);
}

#[test]
fn a_refresh_saves_the_result_only_when_every_plugin_answered() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.plugins.insert("good".into(), on());
    cfg.plugins.insert("bad".into(), on());
    let add = |h: Vec<HostItem>| {
        let mut h = h;
        h.push(item("web1"));
        (h, false)
    };
    let r = refresh_with(&cfg, tmp.path(), &base(), &mut |name, _| match name {
        "good" => Box::new(script(add)),
        _ => Box::new(broken(PluginError::Timeout)),
    });
    assert!(!r.all_ok());
    assert!(load_delta(tmp.path()).is_empty(), "the file is as it was");
    cfg.plugins.remove("bad");
    let r = refresh_with(&cfg, tmp.path(), &base(), &mut |_, _| Box::new(script(add)));
    assert!(r.all_ok());
    assert_eq!(load_delta(tmp.path()).added.len(), 1);
}

#[test]
fn the_host_list_is_the_ssh_files_with_the_saved_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(home.path().join(".ssh/config"), "Host alpha\n  HostName 1.1.1.1\nHost beta\n  HostName 2.2.2.2\n").unwrap();
    let mut cfg = Config::default();
    assert_eq!(aliases(&load_with_plugins(Some(home.path()), &cfg, tmp.path())), ["alpha", "beta"]);
    cfg.plugins.insert("inv".into(), on());
    let mut d = Delta::default();
    d.removed.push("beta".into());
    d.added.push(super::Added { plugin: "inv".into(), item: item("web1") });
    save_delta(tmp.path(), &d).unwrap();
    assert_eq!(aliases(&load_with_plugins(Some(home.path()), &cfg, tmp.path())), ["alpha", "web1"]);
    cfg.plugins.get_mut("inv").unwrap().enabled = false;
    assert_eq!(aliases(&load_with_plugins(Some(home.path()), &cfg, tmp.path())), ["alpha", "beta"], "a plugin that is off changes nothing");
}

#[test]
fn a_real_plugin_process_can_add_change_remove_and_stop() {
    let run = |mode: &str| {
        let mode = mode.to_string();
        let list = vec![("mock".to_string(), on())];
        run_chain_with(&list, &base(), &mut |_, _| Box::new(mock(&mode)))
    };
    let (delta, r) = run("ok");
    assert!(r.all_ok() && delta.removed.is_empty());
    assert_eq!(delta.added.len(), 1);
    assert_eq!((delta.added[0].item.alias.as_str(), delta.added[0].item.port), ("web1", Some(2222)));
    let (delta, _) = run("change");
    assert_eq!(delta.changed[0].hostname.as_deref(), Some("9.9.9.9"));
    assert_eq!(run("remove_all").0.removed.len(), 3);
    assert_eq!(run("stop").1.stopped_by.as_deref(), Some("mock"));
    for mode in ["crash", "hosts_error", "bad_json"] {
        let (_, r) = run(mode);
        assert!(!r.all_ok(), "{mode}");
    }
}

fn tagged(alias: &str, tags: &[&str], meta: &[(&str, &str)]) -> HostItem {
    HostItem {
        tags: tags.iter().map(|t| t.to_string()).collect(),
        meta: meta.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        ..item(alias)
    }
}

#[test]
fn tags_and_meta_are_made_short_and_plain() {
    let mut i = tagged("a", &["  web ", "we\x1bb", "web", "", "x"], &[("reg\x07ion", "eu\x1b[31m"), ("", "no key"), ("id", &"v".repeat(500))]);
    i.tags.extend((0..40).map(|n| format!("t{n}")));
    clean_info(&mut i);
    assert_eq!(&i.tags[..3], ["web", "x", "t0"], "the same word once, and no control character");
    assert!(i.tags.len() == MAX_TAGS);
    assert_eq!(i.meta["region"], "eu[31m");
    assert_eq!(i.meta["id"].len(), MAX_VALUE);
    assert!(!i.meta.contains_key(""));
    let mut long = tagged("b", &[&"t".repeat(100)], &[]);
    clean_info(&mut long);
    assert_eq!(long.tags[0].len(), MAX_TAG);
}

#[test]
fn a_plugin_can_tag_a_host_and_the_next_plugin_sees_the_tags() {
    let first = script(|mut h| {
        h[0].tags = vec!["web".into(), "eu".into()];
        h[0].meta.insert("id".into(), "i-42".into());
        h.push(tagged("web1", &["new"], &[("region", "eu")]));
        (h, false)
    });
    let second = script(|h| {
        assert_eq!(h[0].tags, ["web", "eu"]);
        assert_eq!(h[0].meta["id"], "i-42");
        (h, false)
    });
    let (delta, r) = chain(vec![("one", first), ("two", second)], &base());
    assert!(r.all_ok());
    assert_eq!(delta.changed.len(), 1);
    assert_eq!(delta.changed[0].alias, "alpha");
    assert!(delta.changed[0].hostname.is_none(), "only what changed");
    let list = apply(base(), &delta);
    assert_eq!(list[0].info.tags, ["web", "eu"]);
    assert_eq!(list[0].info.meta["id"], "i-42");
    assert!(list[0].plugin_args.is_empty(), "tags are not ssh arguments");
    let new = list.iter().find(|h| h.alias == "web1").unwrap();
    assert_eq!((new.info.tags.as_slice(), new.info.meta["region"].as_str()), (["new".to_string()].as_slice(), "eu"));
}

#[test]
fn a_plugin_that_leaves_out_the_tags_keeps_them() {
    let mut start = base();
    start[0].info.tags = vec!["keep".into()];
    let bare = script(|h| (h.into_iter().map(|x| HostItem { alias: x.alias, ..HostItem::default() }).collect(), false));
    let (delta, _) = chain(vec![("bare", bare)], &start);
    assert!(delta.is_empty(), "{delta:?}");
}

#[test]
fn the_saved_file_keeps_tags_and_cleans_a_file_that_was_edited() {
    let tmp = tempfile::tempdir().unwrap();
    let p = script(|mut h| {
        h.push(tagged("web1", &["prod"], &[("region", "eu")]));
        (h, false)
    });
    let (delta, _) = chain(vec![("inv", p)], &base());
    save_delta(tmp.path(), &delta).unwrap();
    assert_eq!(load_delta(tmp.path()).added[0].item.tags, ["prod"]);
    let text = r#"{"added":[{"plugin":"inv","alias":"x","tags":["a\u001bb"],"meta":{"k":"v\u0007"}}]}"#;
    std::fs::write(tmp.path().join("plugins/hosts.json"), text).unwrap();
    let got = load_delta(tmp.path());
    assert_eq!((got.added[0].item.tags[0].as_str(), got.added[0].item.meta["k"].as_str()), ("ab", "v"));
}
