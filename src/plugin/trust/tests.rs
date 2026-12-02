use crate::plugin::spec::{PluginSpec, check_command, check_name};
use super::{Approval, Item, allowed_caps, approval, content_hash, new_caps};
use crate::config::Config;

fn item<'a>(kind: &'a str, name: &'a str, content: &'a str) -> Item<'a> {
    Item { kind, name, content }
}

#[test]
fn the_hash_ignores_order_and_sees_every_change() {
    let a = content_hash(&[item("snippet", "a.sh", "x"), item("snippet", "b.sh", "y")]);
    let b = content_hash(&[item("snippet", "b.sh", "y"), item("snippet", "a.sh", "x")]);
    assert_eq!(a, b);
    assert!(a.starts_with("sha256:") && a.len() == 7 + 64);
    assert_ne!(a, content_hash(&[item("snippet", "a.sh", "x"), item("snippet", "b.sh", "z")]), "content");
    assert_ne!(a, content_hash(&[item("snippet", "a.sh", "x")]), "an item removed");
    assert_ne!(a, content_hash(&[item("snippet", "a.sh", "x"), item("env", "b.sh", "y")]), "kind");
    assert_ne!(content_hash(&[item("s", "ab", "c")]), content_hash(&[item("s", "a", "bc")]), "text moved between fields");
    assert_eq!(content_hash(&[]), content_hash(&[]));
}

#[test]
fn a_plugin_needs_the_user_before_it_is_used() {
    let mut spec = PluginSpec { command: vec!["p".into()], ..PluginSpec::default() };
    assert_eq!(approval(&spec, "sha256:a"), Approval::Off);
    spec.enabled = true;
    spec.approved_hash = "sha256:a".into();
    assert_eq!(approval(&spec, "sha256:a"), Approval::Approved);
    assert_eq!(approval(&spec, "sha256:b"), Approval::Changed);
}

#[test]
fn only_the_approved_capabilities_are_allowed() {
    let spec = PluginSpec { caps: vec!["hosts".into()], ..PluginSpec::default() };
    let offered: Vec<String> = ["hosts", "snippets"].map(String::from).into();
    assert_eq!(allowed_caps(&spec, &offered), ["hosts"]);
    assert_eq!(new_caps(&spec, &offered), ["snippets"]);
    assert!(allowed_caps(&PluginSpec::default(), &offered).is_empty());
}

#[test]
fn names_and_commands_are_checked() {
    for ok in ["inventory", "a", "my-plugin_2", "acme.inventory"] {
        assert!(check_name(ok).is_ok(), "{ok}");
    }
    for bad in ["", "Up", "a b", "-x", "_x", "a/b", "..", "a..b", "a.", ".a", &"a".repeat(65)] {
        assert!(check_name(bad).is_err(), "{bad}");
    }
    for ok in ["acme.inventory", "a1.b-2", "x.y"] {
        assert!(crate::plugin::spec::check_plugin_id(ok).is_ok(), "{ok}");
    }
    for bad in ["inventory", "", ".x", "x.", "a.b.c", "Acme.x", "a_b.c", "-a.b", "a.-b", "a b.c"] {
        assert!(crate::plugin::spec::check_plugin_id(bad).is_err(), "{bad}");
    }
    assert!(check_command(&["ssh".into(), "box".into(), "tool".into()]).is_ok());
    assert!(check_command(&[]).is_err());
    assert!(check_command(&[" ".into()]).is_err());
    assert!(check_command(&["a".into(), "b\nc".into()]).is_err());
}

#[test]
fn the_timeout_has_a_default_and_limits() {
    let mut spec = PluginSpec::default();
    assert_eq!(spec.timeout().as_millis(), 5000);
    spec.timeout_ms = Some(1);
    assert_eq!(spec.timeout().as_millis(), 100);
    spec.timeout_ms = Some(u64::MAX);
    assert_eq!(spec.timeout().as_millis(), 120_000);
}

#[test]
fn plugins_are_saved_in_the_config_and_old_files_still_load() {
    let old: Config = toml::from_str("default_profile = \"default\"\n").unwrap();
    assert!(old.plugins.is_empty());
    assert!(!toml::to_string(&old).unwrap().contains("plugins"), "an empty list is not written");

    let mut cfg = Config::default();
    cfg.plugins.insert(
        "inventory".into(),
        PluginSpec {
            command: vec!["ssh".into(), "box".into(), "inv".into()],
            enabled: true,
            caps: vec!["hosts".into()],
            approved_hash: "sha256:abc".into(),
            approved_name: "inventory".into(),
            timeout_ms: Some(2000),
            pass_env: vec!["TOKEN".into()],
            ..PluginSpec::default()
        },
    );
    cfg.plugins.insert("off".into(), PluginSpec { command: vec!["x".into()], ..PluginSpec::default() });
    let text = toml::to_string(&cfg).unwrap();
    assert!(text.contains("[plugins.inventory]") && text.contains("[plugins.off]"), "{text}");
    let off_part = text.split("[plugins.off]").nth(1).unwrap();
    assert!(!off_part.contains("enabled") && !off_part.contains("caps"), "defaults are not written: {off_part}");
    assert_eq!(toml::from_str::<Config>(&text).unwrap(), cfg);
}
