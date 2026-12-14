use std::time::Duration;

use super::{
    CAP, MAX_HOSTS, MAX_TAG, MAX_TAGS, MAX_VALUE, active, asked, base_hosts, clean_info, fetch, interpret, load_with, load_with_plugins, run_chain_with,
    to_item, valid,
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
        let Request::Sync { hosts, .. } = &requests[0] else { panic!("not a sync request") };
        let (hosts, stop) = (self.work)(hosts.clone());
        let hello = HelloReply { protocol: 1, name: "p".into(), version: String::new(), caps: vec![CAP.into()], transports: vec![], encoding: None };
        Ok(Exchange { hello, replies: vec![Reply::Sync { hosts: Some(hosts), stop, snippets: None, profiles: None, envs: None }] })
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

/// Runs the chain of the plugins that the config asks, and keeps the list in `hosts` of the result.
fn refresh_with(
    cfg: &Config,
    _dir: &std::path::Path,
    base: &[HostEntry],
    fresh: bool,
    make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>,
) -> super::Refreshed {
    let (list, mut refreshed) = run_chain_with(fresh, &asked(cfg), base, make);
    refreshed.hosts = Some(list);
    refreshed
}

/// Runs the chain of these plugins, each given by its name and what it does.
fn chain(plugins: Vec<(&str, Script)>, base: &[HostEntry]) -> (Vec<HostEntry>, super::Refreshed) {
    let list: Vec<(String, PluginSpec)> = plugins.iter().map(|(n, _)| (n.to_string(), on())).collect();
    let mut scripts: Vec<(String, Option<Script>)> = plugins.into_iter().map(|(n, s)| (n.to_string(), Some(s))).collect();
    run_chain_with(false, &list, base, &mut |name, _| {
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
    let got = fetch(&on(), &mut p, &input, false).unwrap();
    assert_eq!(got.hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["web1", "db1"]);
    assert_eq!((got.dropped, got.stop), (2, false), "one that is not valid and one that came twice");
}

#[test]
fn fetch_refuses_a_plugin_that_is_off_or_not_approved_for_hosts() {
    let off = PluginSpec { enabled: false, ..on() };
    assert!(fetch(&off, &mut script(|h| (h, false)), &[], false).is_err());
    let no_cap = PluginSpec { caps: vec![], ..on() };
    assert!(fetch(&no_cap, &mut script(|h| (h, false)), &[], false).is_err());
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
    let got = fetch(&on(), &mut One(Exchange { hello: hello(&[CAP]), replies: vec![err] }), &[], false).unwrap_err();
    assert!(got.contains("down"), "{got}");
    let other = Exchange {
        hello: hello(&["snippets"]),
        replies: vec![Reply::Sync { hosts: Some(vec![]), stop: false, snippets: None, profiles: None, envs: None }],
    };
    assert!(fetch(&on(), &mut One(other), &[], false).unwrap_err().contains("does not offer"));
    let wrong = Exchange { hello: hello(&[CAP]), replies: vec![Reply::Hello(hello(&[]))] };
    assert!(fetch(&on(), &mut One(wrong), &[], false).is_err());
    assert!(fetch(&on(), &mut broken(PluginError::Timeout), &[], false).unwrap_err().contains("in time"));
    let many =
        Reply::Sync { hosts: Some((0..=MAX_HOSTS).map(|i| item(&format!("h{i}"))).collect()), stop: false, snippets: None, profiles: None, envs: None };
    let big = Exchange { hello: hello(&[CAP]), replies: vec![many] };
    assert!(fetch(&on(), &mut One(big), &[], false).unwrap_err().contains("the most"));
}

#[test]
fn a_plugin_that_echoes_the_list_changes_nothing() {
    let (list, r) = chain(vec![("echo", script(|h| (h, false)))], &base());
    assert_eq!(list, base());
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
    let (list, r) = chain(vec![("inv", p)], &base());
    let info = r.results[0].1.as_ref().unwrap();
    assert_eq!((info.received, info.hosts, info.added, info.removed), (3, 3, 1, 1));
    assert_eq!(info.text(), "got 3 hosts and gave back 3: 1 added, 1 removed");
    assert_eq!(aliases(&list), ["gamma", "alpha", "web1"], "the order is the order of the plugin");
    assert_eq!(list[0].user.as_deref(), Some("root"));
    assert_eq!(list[0].plugin_args, ["-l", "root"], "ssh gets only what the plugin changed");
    assert!(list[1].plugin_args.is_empty());
    assert_eq!(list[2].source.label(), "inv");
    assert_eq!(list[2].plugin_args, ["-o", "HostName=10.0.0.1", "-p", "2222"]);
}

#[test]
fn a_field_that_the_plugin_leaves_out_keeps_its_value() {
    let p = script(|h| (h.into_iter().map(|x| HostItem { alias: x.alias, ..HostItem::default() }).collect(), false));
    let (list, _) = chain(vec![("bare", p)], &base());
    assert_eq!(list, base());
    let one = interpret(&base(), &[item("alpha")], "x");
    assert_eq!((one[0].hostname.as_deref(), one[0].user.as_deref()), (Some("1.1.1.1"), Some("me")));
    assert_eq!(one[0].source, Source::Config);
}

#[test]
fn a_plugin_sets_the_profile_and_the_environment_of_a_host_and_the_next_plugin_sees_them() {
    let set = HostItem { profile: Some("inv/lean".into()), env: Some("prod".into()), ..item("beta") };
    let one = interpret(&base(), &[set], "x");
    assert_eq!((one[0].info.profile.as_deref(), one[0].info.env.as_deref()), (Some("inv/lean"), Some("prod")));
    let sent = to_item(&one[0]);
    assert_eq!((sent.profile.as_deref(), sent.env.as_deref()), (Some("inv/lean"), Some("prod")));
    // a plugin that leaves them out keeps them
    let again = interpret(&one, &[item("beta")], "y");
    assert_eq!(again[0].info.profile.as_deref(), Some("inv/lean"));
    assert_eq!(again[0].info.env.as_deref(), Some("prod"));
}

#[test]
fn a_plugin_forces_only_its_own_snippets_and_cannot_take_one_away() {
    let one = interpret(&base(), &[HostItem { snippets: vec!["x/no-history".into(), "y/other".into(), "mine".into()], ..item("beta") }], "x");
    assert_eq!(one[0].info.snippets, ["x/no-history"], "a snippet of another plugin or of the user is left out");
    let two = interpret(&one, &[HostItem { snippets: vec!["y/more".into()], ..item("beta") }], "y");
    assert_eq!(two[0].info.snippets, ["x/no-history", "y/more"], "the next plugin adds, and keeps the first");
    let three = interpret(&two, &[item("beta")], "z");
    assert_eq!(three[0].info.snippets, ["x/no-history", "y/more"], "a plugin that says nothing removes nothing");
    assert!(!valid(&HostItem { snippets: vec!["-x".into()], ..item("a") }));
}

#[test]
fn a_profile_or_an_environment_that_looks_like_an_option_drops_the_item() {
    assert!(valid(&HostItem { profile: Some("inv/lean".into()), env: Some("prod".into()), ..item("a") }));
    assert!(!valid(&HostItem { profile: Some("-x".into()), ..item("a") }));
    assert!(!valid(&HostItem { env: Some("a b".into()), ..item("a") }));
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
    let (list, r) = chain(vec![("first", first), ("second", second)], &base());
    assert_eq!(r.results.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["first", "second"]);
    assert_eq!(aliases(&list), ["alpha", "beta", "gamma", "from-second"]);
    assert_eq!(list[3].source.label(), "second");
}

#[test]
fn a_plugin_can_stop_the_chain() {
    let stopper = script(|mut h| {
        h.truncate(1);
        (h, true)
    });
    let never = script(|_| panic!("a plugin after the one that stopped the chain must not run"));
    let (list, r) = chain(vec![("one", script(|h| (h, false))), ("stopper", stopper), ("never", never)], &base());
    assert_eq!(r.stopped_by.as_deref(), Some("stopper"));
    assert_eq!(r.results.len(), 2);
    assert_eq!(aliases(&list), ["alpha"]);
}

#[test]
fn a_plugin_that_fails_is_skipped_and_the_chain_goes_on() {
    let mut bad = broken(PluginError::Closed);
    bad.stderr = "\n  the token has expired\nmore".into();
    let good = script(|mut h| {
        h.push(item("web1"));
        (h, false)
    });
    let (list, r) = chain(vec![("bad", bad), ("good", good)], &base());
    let Err(e) = &r.results[0].1 else { panic!("{:?}", r.results) };
    assert!(e.contains("stopped before") && e.contains("stderr: the token has expired"), "{e}");
    assert!(r.results[1].1.is_ok() && !r.all_ok());
    assert_eq!(aliases(&list), ["alpha", "beta", "gamma", "web1"]);
}

#[test]
fn an_empty_answer_removes_every_host() {
    let (list, _) = chain(vec![("clear", script(|_| (vec![], false)))], &base());
    assert!(list.is_empty());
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
fn the_host_list_is_the_ssh_files_changed_by_the_plugins_that_are_on() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(home.path().join(".ssh/config"), "Host alpha\n  HostName 1.1.1.1\nHost beta\n  HostName 2.2.2.2\n").unwrap();
    let mut cfg = Config::default();
    assert_eq!(aliases(&load_with_plugins(Some(home.path()), &cfg, tmp.path())), ["alpha", "beta"]);
    cfg.plugins.insert("inv".into(), on());
    let mut make = |_: &str, _: &PluginSpec| -> Box<dyn Transport> {
        Box::new(script(|mut h| {
            h.retain(|x| x.alias != "beta");
            h.push(item("web1"));
            (h, false)
        }))
    };
    let (list, r) = load_with(Some(home.path()), &cfg, tmp.path(), false, &active(&cfg), &mut make);
    assert!(r.all_ok());
    assert_eq!(aliases(&list), ["alpha", "web1"]);
    assert_eq!(r.hosts.as_deref(), Some(list.as_slice()));
    cfg.plugins.get_mut("inv").unwrap().enabled = false;
    assert_eq!(aliases(&load_with_plugins(Some(home.path()), &cfg, tmp.path())), ["alpha", "beta"], "a plugin that is off is not asked");
}

#[test]
fn a_real_plugin_process_can_add_change_remove_and_stop() {
    let run = |mode: &str| {
        let mode = mode.to_string();
        let list = vec![("mock".to_string(), on())];
        run_chain_with(false, &list, &base(), &mut |_, _| Box::new(mock(&mode)))
    };
    let (list, r) = run("ok");
    assert!(r.all_ok());
    assert_eq!(aliases(&list), ["alpha", "beta", "gamma", "web1"]);
    assert_eq!((list[3].port.as_deref(), list[3].source.label()), (Some("2222"), "mock"));
    let (list, _) = run("change");
    assert_eq!(list[0].hostname.as_deref(), Some("9.9.9.9"));
    assert!(run("remove_all").0.is_empty());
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
    let (list, r) = chain(vec![("one", first), ("two", second)], &base());
    assert!(r.all_ok());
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
    let (list, _) = chain(vec![("bare", bare)], &start);
    assert_eq!(list, start);
}

#[test]
fn the_base_list_has_every_source_and_each_host_knows_its_source() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(
        home.path().join(".ssh/config"),
        "Host alpha
",
    )
    .unwrap();
    std::fs::write(
        home.path().join(".ssh/known_hosts"),
        "beta ssh-ed25519 AAAA
",
    )
    .unwrap();
    let mut cfg = Config::default();
    cfg.hosts.entry("alpha".into()).or_default();
    cfg.hosts.entry("old".into()).or_default();
    let list = base_hosts(Some(home.path()), &cfg);
    let sources: Vec<(&str, &str)> = list.iter().map(|h| (h.alias.as_str(), h.source.label())).collect();
    assert_eq!(sources, [("alpha", "config"), ("beta", "known_hosts"), ("old", "history")]);
    assert_eq!(to_item(&list[2]).source.as_deref(), Some("history"), "a plugin sees where the host came from");
    assert_eq!(aliases(&base_hosts(None, &cfg)), ["alpha", "old"], "the history needs no ssh file");
}

#[test]
fn a_plugin_that_empties_the_list_removes_the_hosts_of_every_source() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(
        home.path().join(".ssh/config"),
        "Host alpha
",
    )
    .unwrap();
    std::fs::write(
        home.path().join(".ssh/known_hosts"),
        "beta ssh-ed25519 AAAA
",
    )
    .unwrap();
    let mut cfg = Config::default();
    cfg.hosts.entry("old".into()).or_default();
    cfg.plugins.insert("inv".into(), on());
    let base = base_hosts(Some(home.path()), &cfg);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen_by_plugin = seen.clone();
    let mut make = move |_: &str, _: &PluginSpec| -> Box<dyn Transport> {
        let seen = seen_by_plugin.clone();
        Box::new(Script {
            work: Box::new(move |input| {
                *seen.borrow_mut() = input.iter().map(|h| h.source.clone().unwrap()).collect::<Vec<_>>();
                (Vec::new(), false)
            }),
            fails: None,
            stderr: String::new(),
        })
    };
    let refreshed = refresh_with(&cfg, tmp.path(), &base, false, &mut make);
    assert!(refreshed.all_ok());
    assert_eq!(*seen.borrow(), ["config", "known_hosts", "history"], "the plugin got every host with its source");
    assert!(refreshed.hosts.unwrap().is_empty());
}

#[test]
fn the_source_is_what_sx_knows_and_never_what_the_plugin_says() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.hosts.entry("ls".into()).or_default();
    cfg.hosts.entry("web1".into()).or_default();
    cfg.plugins.insert("inv".into(), on());
    let base = base_hosts(None, &cfg);
    // The plugin says `config` for both history hosts, gives `web1` its own fields, and adds a host.
    let mut make = |_: &str, _: &PluginSpec| -> Box<dyn Transport> {
        Box::new(Script {
            work: Box::new(|mut input| {
                input.iter_mut().for_each(|h| h.source = Some("config".into()));
                input[1].hostname = Some("10.1.1.1".into());
                let mut mine = item("example1");
                mine.source = Some("known_hosts".into());
                input.push(mine);
                (input, false)
            }),
            fails: None,
            stderr: String::new(),
        })
    };
    let list = refresh_with(&cfg, tmp.path(), &base, false, &mut make).hosts.unwrap();
    let seen: Vec<(&str, &str)> = list.iter().map(|h| (h.alias.as_str(), h.source.label())).collect();
    assert_eq!(
        seen,
        [("ls", "history"), ("web1", "inv"), ("example1", "inv")],
        "a host that comes back as it was stays in the history, and the plugin has priority for the others"
    );
    assert_eq!(list[1].hostname.as_deref(), Some("10.1.1.1"));
}

#[test]
fn a_host_that_a_plugin_added_keeps_its_source_after_the_user_connects_to_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.plugins.insert("inv".into(), on());
    let mut make = |_: &str, _: &PluginSpec| -> Box<dyn Transport> {
        Box::new(script(|mut input| {
            let mut mine = item("example1");
            mine.hostname = Some("192.0.2.10".into());
            input.retain(|h| h.alias != "example1");
            input.push(mine);
            (input, false)
        }))
    };
    let sources = |cfg: &Config, make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn Transport>| {
        let r = refresh_with(cfg, tmp.path(), &base_hosts(None, cfg), false, make);
        assert!(r.all_ok());
        r.hosts.unwrap().iter().map(|h| format!("{}:{}", h.alias, h.source.label())).collect::<Vec<_>>()
    };
    assert_eq!(sources(&cfg, &mut make), ["example1:inv"]);
    // The user connects: the config of sx now has the host.
    cfg.hosts.entry("example1".into()).or_default();
    assert_eq!(sources(&cfg, &mut make), ["example1:inv"], "the plugin still gives it");
    // The plugin stops giving the host: it is in the history only.
    let mut none = |_: &str, _: &PluginSpec| -> Box<dyn Transport> { Box::new(script(|input| (input, false))) };
    assert_eq!(sources(&cfg, &mut none), ["example1:history"]);
}

/// Wraps a transport and records each sync request: the `fresh` flag and how many hosts it carried.
struct Counting {
    inner: Box<dyn Transport>,
    log: std::rc::Rc<std::cell::RefCell<Vec<(String, bool, usize)>>>,
    name: String,
}

impl Transport for Counting {
    fn exchange(&mut self, requests: &[Request], t: Duration) -> Result<Exchange, PluginError> {
        for r in requests {
            if let Request::Sync { fresh, hosts } = r {
                self.log.borrow_mut().push((self.name.clone(), *fresh, hosts.len()));
            }
        }
        self.inner.exchange(requests, t)
    }

    fn stderr(&self) -> &str {
        self.inner.stderr()
    }
}

fn both(caps: &[&str]) -> PluginSpec {
    PluginSpec { command: vec!["x".into()], enabled: true, caps: caps.iter().map(|c| c.to_string()).collect(), ..PluginSpec::default() }
}

#[test]
fn a_refresh_asks_a_plugin_once_for_hosts_and_content_and_passes_fresh_on() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.plugins.insert("inv".into(), both(&["hosts", "snippets"]));
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    for fresh in [true, false] {
        log.borrow_mut().clear();
        let l = log.clone();
        let mut make = move |name: &str, _: &PluginSpec| -> Box<dyn Transport> {
            Box::new(Counting { inner: Box::new(mock("show_fresh")), log: l.clone(), name: name.into() })
        };
        let r = refresh_with(&cfg, tmp.path(), &base(), fresh, &mut make);
        assert!(r.all_ok(), "{r:?}");
        assert_eq!(*log.borrow(), [("inv".to_string(), fresh, 3)], "one request carries the hosts and the flag");
        assert_eq!(r.content.len(), 1);
        assert_eq!(r.content[0].1.as_ref().unwrap().count, 1, "the content comes from the same answer");
        assert_eq!(r.results[0].1.as_ref().unwrap().received, 3);
    }
}

#[test]
fn a_plugin_with_only_content_gets_no_hosts_and_a_plugin_with_only_hosts_is_not_asked_for_content() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.plugins.insert("a".into(), both(&["snippets"]));
    cfg.plugins.insert("b".into(), both(&["hosts"]));
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let l = log.clone();
    let mut make =
        move |name: &str, _: &PluginSpec| -> Box<dyn Transport> { Box::new(Counting { inner: Box::new(mock("ok")), log: l.clone(), name: name.into() }) };
    let r = refresh_with(&cfg, tmp.path(), &base(), false, &mut make);
    let log = log.borrow();
    assert_eq!(
        log.iter().map(|(n, _, h)| (n.as_str(), *h)).collect::<Vec<_>>(),
        [("a", 0), ("b", 3)],
        "a plugin without hosts approved never sees the hosts"
    );
    assert_eq!(r.content.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["a"]);
    assert_eq!(r.results.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["b"]);
}

#[test]
fn a_plugin_that_ends_the_chain_does_not_stop_the_content_of_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.plugins.insert("a".into(), both(&["hosts"]));
    cfg.plugins.insert("b".into(), both(&["hosts", "snippets"]));
    cfg.plugins.insert("c".into(), both(&["hosts"]));
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let l = log.clone();
    let mut make = move |name: &str, _: &PluginSpec| -> Box<dyn Transport> {
        let mode = if name == "a" { "stop" } else { "ok" };
        Box::new(Counting { inner: Box::new(mock(mode)), log: l.clone(), name: name.into() })
    };
    let r = refresh_with(&cfg, tmp.path(), &base(), false, &mut make);
    assert_eq!(r.stopped_by.as_deref(), Some("a"));
    // `b` is asked for its content with no hosts. `c` has nothing else to give, so it is not asked.
    assert_eq!(log.borrow().iter().map(|(n, _, h)| (n.as_str(), *h)).collect::<Vec<_>>(), [("a", 3), ("b", 0)]);
    assert_eq!(r.content.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["b"]);
    assert_eq!(r.results.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["a"], "the hosts of `b` do not count");
}

#[test]
fn content_that_is_not_valid_does_not_spoil_the_hosts_of_the_same_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.plugins.insert("inv".into(), both(&["hosts", "snippets"]));
    let mut make = |_: &str, _: &PluginSpec| -> Box<dyn Transport> { Box::new(mock("bad_name")) };
    let r = refresh_with(&cfg, tmp.path(), &base(), false, &mut make);
    assert!(r.all_ok(), "the hosts are fine");
    assert!(r.content[0].1.as_ref().unwrap_err().contains("../x"));
    assert!(r.hosts.unwrap().iter().any(|h| h.alias == "web1"), "the hosts are in the list");
}

#[test]
fn a_keep_alive_of_a_plugin_becomes_a_server_alive_option() {
    let p = script(|mut h| {
        h[0].keepalive = Some(30);
        h.push(HostItem { hostname: Some("10.0.0.1".into()), keepalive: Some(0), ..item("web1") });
        h.push(HostItem { keepalive: Some(90_000), ..item("far") });
        (h, false)
    });
    let (list, r) = chain(vec![("inv", p)], &base());
    assert_eq!(r.results[0].1.as_ref().unwrap().dropped, 1, "more than a day is not valid");
    assert_eq!(list[0].plugin_args, ["-o", "ServerAliveInterval=30"]);
    let new = list.iter().find(|h| h.alias == "web1").unwrap();
    assert_eq!(new.plugin_args, ["-o", "HostName=10.0.0.1", "-o", "ServerAliveInterval=0"]);
    assert!(list[1].plugin_args.is_empty());
}
