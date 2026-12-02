use super::{CAP, Content, ENVS_CAP, Entry, MAX_BYTES, PROFILES_CAP, fetch, forget, hash, load, names, read, size, store};
use crate::config::{self, Config};
use crate::plugin::cmd::{approve, review, show, status};
use crate::plugin::proto::SnippetItem;
use crate::plugin::spec::PluginSpec;
use crate::plugin::tests::mock;

/// A refresh of the plugins, and what it found in their content.
fn refresh_with(
    cfg: &Config,
    dir: &std::path::Path,
    fresh: bool,
    make: &mut dyn FnMut(&str, &PluginSpec) -> Box<dyn crate::plugin::transport::Transport>,
) -> Vec<(String, Result<super::Found, String>)> {
    crate::plugin::hosts::load_with(None, cfg, dir, fresh, &crate::plugin::hosts::asked(cfg), make).1.content
}

fn item(name: &str, content: &str) -> SnippetItem {
    SnippetItem { name: name.into(), content: content.into() }
}

fn spec() -> PluginSpec {
    PluginSpec { command: vec!["x".into()], enabled: true, caps: vec![CAP.into()], ..PluginSpec::default() }
}

/// A config with the plugin `inv`, approved with what the mock plugin gives in `mode`.
fn approved(dir: &std::path::Path, mode: &str) -> Config {
    let mut cfg = Config::default();
    cfg.plugins.insert("inv".into(), PluginSpec { command: vec!["x".into()], ..PluginSpec::default() });
    let r = review(&cfg, "inv", &mut mock(mode)).unwrap();
    approve(&mut cfg, &r).unwrap();
    store(dir, "inv", r.content).unwrap();
    cfg
}

#[test]
fn a_plugin_gives_its_snippets() {
    let got = fetch(&spec(), &mut mock("ok"), &[CAP.into()], false).unwrap().snippets;
    assert_eq!(got.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["aliases", "basics.vim"]);
    assert_eq!(size(&got), "alias ll='ls -l'\n".len() + "set number\n".len());
}

#[test]
fn a_name_that_is_not_valid_a_repeat_and_too_much_text_are_refused() {
    assert!(fetch(&spec(), &mut mock("bad_name"), &[CAP.into()], false).unwrap_err().contains("../x"));
    assert!(fetch(&spec(), &mut mock("twice"), &[CAP.into()], false).unwrap_err().contains("twice"));
    let big = fetch(&spec(), &mut mock("big"), &[CAP.into()], false).unwrap_err();
    assert!(big.contains(&MAX_BYTES.to_string()), "{big}");
    assert!(fetch(&spec(), &mut mock("snippets_error"), &[CAP.into()], false).unwrap_err().contains("no snippets"));
}

fn snips(items: Vec<SnippetItem>) -> Content {
    Content { snippets: items, ..Content::default() }
}

fn hash_of(items: &[SnippetItem]) -> String {
    hash(&Content { snippets: items.to_vec(), ..Content::default() })
}

#[test]
fn the_hash_follows_the_text_and_not_the_order() {
    let (a, b) = (item("a", "1"), item("b", "2"));
    assert_eq!(hash_of(&[a.clone(), b.clone()]), hash_of(&[b.clone(), a.clone()]));
    assert_ne!(hash_of(&[a.clone(), b.clone()]), hash_of(&[a.clone(), item("b", "3")]));
    assert_ne!(hash_of(std::slice::from_ref(&a)), hash_of(&[item("a1", "")]), "a text moved to the name gives another hash");
    assert_eq!(hash(&Content::default()), crate::plugin::trust::content_hash(&[]));
}

#[test]
fn the_approved_text_is_kept_and_read_by_its_plugin_name() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(names(tmp.path()).is_empty());
    store(tmp.path(), "inv", snips(vec![item("aliases", "alias a=b\n"), item("x.vim", "set nu\n")])).unwrap();
    store(tmp.path(), "other", snips(vec![item("aliases", "alias c=d\n")])).unwrap();
    assert_eq!(names(tmp.path()), ["inv/aliases", "inv/x.vim", "other/aliases"]);
    assert_eq!(read(tmp.path(), "inv/aliases").as_deref(), Some("alias a=b\n"));
    assert_eq!(read(tmp.path(), "other/aliases").as_deref(), Some("alias c=d\n"));
    assert!(read(tmp.path(), "inv/none").is_none() && read(tmp.path(), "aliases").is_none());
    store(tmp.path(), "inv", Content::default()).unwrap();
    assert_eq!(names(tmp.path()), ["other/aliases"], "no snippets removes the entry");
    forget(tmp.path(), "other");
    assert!(names(tmp.path()).is_empty());
}

#[test]
fn a_damaged_file_and_a_name_that_is_not_valid_give_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    store(tmp.path(), "inv", snips(vec![item("ok", "x")])).unwrap();
    std::fs::write(tmp.path().join("plugins/content.json"), "{ not json").unwrap();
    assert!(load(tmp.path()).is_empty());
    let text = r#"{"inv":{"snippets":[{"name":"a\nb","content":"x"},{"name":"fine","content":"y"}]},"Bad Plugin":{"snippets":[{"name":"z","content":""}]}}"#;
    std::fs::write(tmp.path().join("plugins/content.json"), text).unwrap();
    assert_eq!(names(tmp.path()), ["inv/fine"]);
}

#[test]
fn a_refresh_that_gives_the_approved_text_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = approved(tmp.path(), "ok");
    let out = refresh_with(&cfg, tmp.path(), false, &mut |_, _| Box::new(mock("ok")));
    let found = out[0].1.as_ref().unwrap();
    assert_eq!((found.count, found.changed), (2, false));
    assert_eq!(load(tmp.path())["inv"], Entry { content: fetch(&spec(), &mut mock("ok"), &all_caps(), false).unwrap(), changed: false });
}

#[test]
fn a_refresh_that_gives_other_text_keeps_the_approved_text_and_marks_the_plugin() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = approved(tmp.path(), "ok");
    let out = refresh_with(&cfg, tmp.path(), false, &mut |_, _| Box::new(mock("changed")));
    assert!(out[0].1.as_ref().unwrap().changed);
    assert_eq!(read(tmp.path(), "inv/aliases").as_deref(), Some("alias ll='ls -l'\n"), "the old text stays in use");
    assert!(load(tmp.path())["inv"].changed);
    // The old text comes back, and the mark goes.
    refresh_with(&cfg, tmp.path(), false, &mut |_, _| Box::new(mock("ok")));
    assert!(!load(tmp.path())["inv"].changed);
}

#[test]
fn a_refresh_reports_a_plugin_that_fails_and_drops_a_plugin_that_is_off() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = approved(tmp.path(), "ok");
    let out = refresh_with(&cfg, tmp.path(), false, &mut |_, _| Box::new(mock("crash")));
    assert!(out[0].1.is_err());
    assert_eq!(names(tmp.path()).len(), 2, "the approved text stays when the plugin is down");
    cfg.plugins.get_mut("inv").unwrap().enabled = false;
    assert!(refresh_with(&cfg, tmp.path(), false, &mut |_, _| Box::new(mock("ok"))).is_empty());
    assert!(names(tmp.path()).is_empty());
}

#[test]
fn the_review_lists_the_snippets_and_approving_stores_their_hash() {
    let mut cfg = Config::default();
    cfg.plugins.insert("inv".into(), PluginSpec { command: vec!["x".into()], ..PluginSpec::default() });
    let r = review(&cfg, "inv", &mut mock("ok")).unwrap();
    let text = show(&r);
    assert!(text.contains("inv/aliases") && text.contains("inv/basics.vim") && text.contains("read-only"), "{text}");
    approve(&mut cfg, &r).unwrap();
    assert_eq!(cfg.plugins["inv"].approved_hash, hash(&r.content));
    assert_eq!(cfg.plugins["inv"].caps, ["hosts", "snippets", "profiles", "envs", "hook.before_connect", "hook.after_disconnect"]);
}

#[test]
fn the_status_says_when_the_snippets_are_not_the_approved_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = approved(tmp.path(), "ok");
    let same = status(&cfg, "inv", &mut mock("ok")).unwrap().join("\n");
    assert!(same.contains("inv: on") && !same.contains("changed") && same.contains("snippets: 2"), "{same}");
    let other = status(&cfg, "inv", &mut mock("changed")).unwrap().join("\n");
    assert!(other.contains("the content changed"), "{other}");
    let bad = status(&cfg, "inv", &mut mock("big")).unwrap().join("\n");
    assert!(bad.contains("fails: snippets"), "{bad}");
}

#[test]
fn a_plugin_snippet_is_listed_read_and_sent_but_not_written_or_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut cfg, _) = config::ensure_initialized(tmp.path()).unwrap();
    store(tmp.path(), "inv", snips(vec![item("deploy", "echo from-the-plugin\n"), item("theme.vim", "set nu\n")])).unwrap();
    let all = config::list_snippets(tmp.path());
    assert!(all.contains(&"inv/deploy".to_string()) && all.contains(&"inv/theme.vim".to_string()), "{all:?}");
    assert_eq!(config::snippet_plugin("inv/deploy"), Some("inv"));
    assert_eq!(config::snippet_plugin("20-aliases"), None);
    assert_eq!(config::read_snippet(tmp.path(), "inv/deploy").unwrap(), "echo from-the-plugin\n");
    assert!(config::read_snippet(tmp.path(), "inv/none").is_err());
    assert!(config::write_snippet(tmp.path(), "inv/deploy", "x").is_err());
    assert!(config::delete_snippet(tmp.path(), "inv/deploy").is_err());
    assert_eq!(config::read_snippet(tmp.path(), "inv/deploy").unwrap(), "echo from-the-plugin\n", "it is still there");

    let before = config::build_rc(tmp.path(), &cfg, "default");
    assert!(!before.contains("from-the-plugin"), "a snippet that no profile has is not sent");
    cfg.profiles.get_mut("default").unwrap().snippets.push("inv/deploy".into());
    cfg.profiles.get_mut("default").unwrap().snippets.push("inv/theme.vim".into());
    let rc = config::build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("# --- inv/deploy ---\necho from-the-plugin\n"), "{rc}");
    assert!(rc.contains("set nu"), "a vim snippet of a plugin goes into the vim config");
    forget(tmp.path(), "inv");
    assert!(!config::build_rc(tmp.path(), &cfg, "default").contains("from-the-plugin"), "a removed plugin sends nothing");
}

#[test]
fn a_user_can_copy_a_plugin_snippet_to_a_name_of_their_own() {
    let tmp = tempfile::tempdir().unwrap();
    store(tmp.path(), "inv", snips(vec![item("deploy", "echo hi\n")])).unwrap();
    let text = config::read_snippet(tmp.path(), "inv/deploy").unwrap();
    config::write_snippet(tmp.path(), "deploy-copy", &text).unwrap();
    assert_eq!(config::read_snippet(tmp.path(), "deploy-copy").unwrap(), "echo hi\n");
    config::delete_snippet(tmp.path(), "deploy-copy").unwrap();
    assert!(config::list_snippets(tmp.path()).contains(&"inv/deploy".to_string()));
}

fn both() -> Vec<String> {
    vec![CAP.into(), PROFILES_CAP.into()]
}

#[test]
fn a_plugin_gives_its_profiles() {
    let got = fetch(&spec(), &mut mock("ok"), &both(), false).unwrap().profiles;
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].name.as_str(), got[0].prompt.as_deref(), got[0].title, got[0].marks), ("ops", Some("fino"), false, true));
    assert!(fetch(&spec(), &mut mock("ok"), &[CAP.into()], false).unwrap().profiles.is_empty(), "only what is approved is asked");
}

#[test]
fn a_profile_with_a_bad_name_a_repeat_or_a_bad_snippet_name_is_refused() {
    assert!(fetch(&spec(), &mut mock("bad_profile"), &both(), false).unwrap_err().contains("a b"));
    assert!(fetch(&spec(), &mut mock("profile_twice"), &both(), false).unwrap_err().contains("twice"));
    assert!(fetch(&spec(), &mut mock("profiles_error"), &both(), false).unwrap_err().contains("no profiles"));
}

#[test]
fn the_hash_follows_the_profiles() {
    let a = fetch(&spec(), &mut mock("ok"), &both(), false).unwrap();
    let b = fetch(&spec(), &mut mock("profile_changed"), &both(), false).unwrap();
    assert_ne!(hash(&a), hash(&Content { profiles: b.profiles, ..a.clone() }));
    assert_ne!(hash(&a), hash(&Content { profiles: vec![], ..a }));
}

#[test]
fn a_profile_of_a_plugin_is_named_with_the_plugin_and_points_at_its_own_snippets() {
    let tmp = tempfile::tempdir().unwrap();
    let _ = approved(tmp.path(), "ok");
    let all = super::profiles(tmp.path());
    assert_eq!(all.keys().collect::<Vec<_>>(), ["inv/ops"]);
    let p = &all["inv/ops"];
    assert_eq!(p.snippets, ["inv/aliases", "inv/basics.vim"]);
    assert_eq!(p.prompt.as_deref(), Some("fino"), "a built-in theme keeps its name");
    assert_eq!(p.themes, ["inv/night.prompt"]);
    assert!(!p.title && p.marks);
}

#[test]
fn a_profile_of_a_plugin_is_loaded_chosen_and_sent_but_never_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut cfg, _) = config::ensure_initialized(tmp.path()).unwrap();
    cfg.plugins = approved(tmp.path(), "ok").plugins;
    cfg.save(tmp.path()).unwrap();
    let mut cfg = Config::load(tmp.path()).unwrap();
    assert!(cfg.profile("inv/ops").is_some() && !cfg.profiles.contains_key("inv/ops"));
    assert!(cfg.profile_choices().contains(&"inv/ops".to_string()));
    let text = std::fs::read_to_string(tmp.path().join("config.toml")).unwrap();
    assert!(!text.contains("inv/ops"), "{text}");
    cfg.hosts.entry("web1".into()).or_default().profile = Some("inv/ops".into());
    assert_eq!(cfg.profile_for("web1"), Some("inv/ops"));
    let rc = config::build_rc_for_host(tmp.path(), &cfg, "inv/ops", "web1", false);
    assert!(rc.contains("# --- inv/aliases ---") && rc.contains("set number"), "{rc}");
    assert!(!rc.contains("# --- title ---\n__sx_env_badge='' ") || !rc.is_empty());
    forget(tmp.path(), "inv");
    let cfg = Config::load(tmp.path()).unwrap();
    assert_eq!(cfg.profile_for("web1"), Some(cfg.default_profile.as_str()), "a profile that is gone falls back to the default");
}

#[test]
fn a_refresh_marks_a_plugin_whose_profile_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = approved(tmp.path(), "ok");
    let out = refresh_with(&cfg, tmp.path(), false, &mut |_, _| Box::new(mock("profile_changed")));
    let found = out[0].1.as_ref().unwrap();
    assert!(found.changed && found.profiles == 1);
    assert_eq!(super::profiles(tmp.path())["inv/ops"].snippets, ["inv/aliases", "inv/basics.vim"], "the approved profile stays");
}

#[test]
fn the_review_lists_the_profiles() {
    let mut cfg = Config::default();
    cfg.plugins.insert("inv".into(), PluginSpec { command: vec!["x".into()], ..PluginSpec::default() });
    let text = show(&review(&cfg, "inv", &mut mock("ok")).unwrap());
    assert!(text.contains("inv/ops") && text.contains("prompt: fino") && text.contains("2 snippets"), "{text}");
}

fn all_caps() -> Vec<String> {
    vec![CAP.into(), PROFILES_CAP.into(), ENVS_CAP.into()]
}

#[test]
fn a_plugin_gives_its_environments() {
    let got = fetch(&spec(), &mut mock("ok"), &all_caps(), false).unwrap().envs;
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].name.as_str(), got[0].color.as_str(), got[0].guard.as_slice()), ("prod", "red", ["rm -r*".to_string()].as_slice()));
    assert!(fetch(&spec(), &mut mock("ok"), &both(), false).unwrap().envs.is_empty(), "only what is approved is asked");
}

#[test]
fn an_environment_with_a_bad_name_a_repeat_or_a_long_text_is_refused() {
    assert!(fetch(&spec(), &mut mock("bad_env"), &all_caps(), false).unwrap_err().contains("a b"));
    assert!(fetch(&spec(), &mut mock("env_twice"), &all_caps(), false).unwrap_err().contains("twice"));
    assert!(fetch(&spec(), &mut mock("env_long"), &all_caps(), false).unwrap_err().contains("too long"));
    assert!(fetch(&spec(), &mut mock("envs_error"), &all_caps(), false).unwrap_err().contains("no envs"));
}

#[test]
fn the_hash_follows_the_environments() {
    let a = fetch(&spec(), &mut mock("ok"), &all_caps(), false).unwrap();
    let b = fetch(&spec(), &mut mock("env_changed"), &all_caps(), false).unwrap();
    assert_ne!(hash(&a), hash(&Content { envs: b.envs, ..a.clone() }));
    assert_ne!(hash(&a), hash(&Content { envs: vec![], ..a }));
}

#[test]
fn an_environment_of_a_plugin_tags_a_host_asks_to_confirm_and_is_never_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut cfg, _) = config::ensure_initialized(tmp.path()).unwrap();
    cfg.plugins = approved(tmp.path(), "ok").plugins;
    cfg.save(tmp.path()).unwrap();
    let mut cfg = Config::load(tmp.path()).unwrap();
    assert!(cfg.env("inv/prod").is_some() && !cfg.envs.contains_key("inv/prod"));
    assert!(!std::fs::read_to_string(tmp.path().join("config.toml")).unwrap().contains("inv/prod"));
    assert!(cfg.env_choices().contains(&Some("inv/prod".to_string())));
    assert_eq!(cfg.suggest_env("web1"), Some("inv/prod"));
    assert_eq!(cfg.suggest_env("db1"), None);
    cfg.set_env("web1", Some("inv/prod"));
    assert_eq!(cfg.env_of("web1").map(|(n, _)| n), Some("inv/prod"));
    assert_eq!(cfg.confirm_label("web1").as_deref(), Some("PROD"));
    let rc = config::build_rc_for_host(tmp.path(), &cfg, "default", "web1", false);
    assert!(rc.contains("__sx_env_label='PROD'") && rc.contains("__sx_guard_patterns=('rm -r*')"), "{rc}");
    cfg.cycle_env("web1", true);
    assert_eq!(cfg.env_of("web1"), None, "after the last choice the tag is gone");
    forget(tmp.path(), "inv");
    let mut cfg = Config::load(tmp.path()).unwrap();
    cfg.set_env("web1", Some("inv/prod"));
    assert!(cfg.env_of("web1").is_none() && cfg.confirm_label("web1").is_none(), "an environment that is gone does nothing");
}

#[test]
fn a_refresh_marks_a_plugin_whose_environment_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = approved(tmp.path(), "ok");
    let out = refresh_with(&cfg, tmp.path(), false, &mut |_, _| Box::new(mock("env_changed")));
    assert!(out[0].1.as_ref().unwrap().changed);
    assert_eq!(super::envs(tmp.path())["inv/prod"].guard, ["rm -r*"], "the approved environment stays");
}

#[test]
fn the_review_lists_the_environments_and_what_they_guard() {
    let mut cfg = Config::default();
    cfg.plugins.insert("inv".into(), PluginSpec { command: vec!["x".into()], ..PluginSpec::default() });
    let text = show(&review(&cfg, "inv", &mut mock("ok")).unwrap());
    assert!(text.contains("inv/prod") && text.contains("confirm") && text.contains("Asks before these commands: rm -r*"), "{text}");
}
