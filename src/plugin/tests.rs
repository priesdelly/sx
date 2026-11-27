use std::time::{Duration, Instant};

use super::proto::{self, ErrorCode, Frame, HelloReply, HostItem, Reply, Request};
use super::transport::{PluginError, StdioTransport, Transport};

/// A plugin for the tests is this test binary, started again to run `mock_child`. The test is a
/// plugin when `SX_MOCK_PLUGIN` names a behaviour, and it does nothing in a normal run. A mode
/// makes the plugin slow, broken or rude, so a test can check what sx does with it.
#[test]
fn mock_child() {
    use std::io::{BufRead, Write};

    use serde_json::{Value, json};

    fn reply(id: u64, mut body: Value) {
        body["v"] = json!(1);
        body["id"] = json!(id);
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{body}");
        let _ = out.flush();
    }
    fn hello(id: u64, protocol: u64, name: &str, version: &str) {
        reply(id, json!({"type": "hello", "protocol": protocol, "name": name, "version": version, "caps": ["hosts", "snippets", "profiles", "envs"], "transports": ["stdio"]}));
    }

    let Ok(mode) = std::env::var("SX_MOCK_PLUGIN") else { return };
    match mode.as_str() {
        "slow" => std::thread::sleep(Duration::from_secs(30)),
        "bad_json" => println!("{{ this is not json }}"),
        "huge" => println!("{}", "a".repeat(5 * 1024 * 1024)),
        "noisy_stdout" => println!("a banner that is not JSON"),
        _ => {}
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let id = msg["id"].as_u64().unwrap_or(0);
        match (msg["type"].as_str().unwrap_or(""), mode.as_str()) {
            ("hello", "bad_version") => hello(id, 99, "mock", "0.1.0"),
            ("hello", "crash") => std::process::exit(3),
            ("hello", "refuse") => reply(id, json!({"type": "error", "code": "denied", "message": "no"})),
            ("hello", "wrong_id") => hello(id + 40, 1, "mock", "0.1.0"),
            ("hello", "stderr") => {
                eprintln!("the plugin says hello on stderr");
                hello(id, 1, "mock", "0.1.0");
            }
            ("hello", "env") => {
                // `CARGO_MANIFEST_DIR` is set for the test binary, so sx must not hand it on.
                let name = std::env::var("SX_PLUGIN_NAME").unwrap_or_default();
                let leak = if std::env::var("CARGO_MANIFEST_DIR").is_ok() { "leak" } else { "clean" };
                hello(id, 1, &name, leak);
            }
            ("hello", _) => hello(id, 1, "mock", "0.1.0"),
            ("hosts", "hosts_error") => reply(id, json!({"type": "error", "code": "unsupported", "message": "no hosts"})),
            ("hosts", mode) => {
                // The plugin gets the list and answers with the list it wants.
                let mut list: Vec<Value> = msg["hosts"].as_array().cloned().unwrap_or_default();
                let mut stop = false;
                match mode {
                    "remove_all" => list.clear(),
                    "change" => {
                        for h in &mut list {
                            if h["alias"] == "alpha" {
                                h["hostname"] = json!("9.9.9.9");
                            }
                        }
                    }
                    "stop" => {
                        list.push(json!({"alias": "stopper"}));
                        stop = true;
                    }
                    _ => list.push(json!({"alias": "web1", "hostname": "10.0.0.1", "user": "deploy", "port": 2222, "tags": ["prod"], "meta": {"region": "eu"}})),
                }
                reply(id, json!({"type": "hosts", "hosts": list, "stop": stop}));
            }
            ("envs", "envs_error") => reply(id, json!({"type": "error", "code": "internal", "message": "no envs"})),
            ("envs", mode) => {
                let list = match mode {
                    "bad_env" => json!([{"name": "a b"}]),
                    "env_twice" => json!([{"name": "prod"}, {"name": "prod"}]),
                    "env_long" => json!([{"name": "prod", "guard": ["x".repeat(300)]}]),
                    "env_changed" => json!([{"name": "prod", "color": "red", "patterns": ["web*"], "features": ["badge"], "guard": []}]),
                    _ => json!([{"name": "prod", "label": "PROD", "color": "red", "patterns": ["web*"], "features": ["badge", "title", "confirm", "guard"], "guard": ["rm -r*"]}]),
                };
                reply(id, json!({"type": "envs", "envs": list}));
            }
            ("profiles", "profiles_error") => reply(id, json!({"type": "error", "code": "internal", "message": "no profiles"})),
            ("profiles", mode) => {
                let list = match mode {
                    "bad_profile" => json!([{"name": "ops", "snippets": ["a b"]}]),
                    "profile_twice" => json!([{"name": "ops"}, {"name": "ops"}]),
                    "profile_changed" => json!([{"name": "ops", "snippets": ["aliases", "extra"], "prompt": "fino"}]),
                    _ => json!([{"name": "ops", "snippets": ["aliases", "basics.vim"], "prompt": "fino", "themes": ["night.prompt"], "title": false}]),
                };
                reply(id, json!({"type": "profiles", "profiles": list}));
            }
            ("snippets", "snippets_error") => reply(id, json!({"type": "error", "code": "internal", "message": "no snippets"})),
            ("snippets", mode) => {
                let list = match mode {
                    "bad_name" => json!([{"name": "../x", "content": "echo hi\n"}]),
                    "twice" => json!([{"name": "a", "content": ""}, {"name": "a", "content": ""}]),
                    "big" => json!([{"name": "big", "content": "#".repeat(9 * 1024)}]),
                    "changed" => json!([{"name": "aliases", "content": "alias ll='ls -la'\n"}]),
                    _ => json!([{"name": "aliases", "content": "alias ll='ls -l'\n"}, {"name": "basics.vim", "content": "set number\n"}]),
                };
                reply(id, json!({"type": "snippets", "snippets": list}));
            }
            _ => reply(id, json!({"type": "error", "code": "unsupported", "message": "unknown request"})),
        }
    }
    std::process::exit(0);
}

/// The transport for a plugin that behaves as `mode` says.
pub(super) fn mock(mode: &str) -> StdioTransport {
    let exe = std::env::current_exe().unwrap().display().to_string();
    let argv = ["plugin::tests::mock_child", "--exact", "--nocapture", "-q"].map(String::from);
    let mut plugin = StdioTransport::new("mock", std::iter::once(exe).chain(argv).collect());
    plugin.extra_env.push(("SX_MOCK_PLUGIN".into(), mode.into()));
    plugin
}

const SECS: Duration = Duration::from_secs(10);

#[test]
fn a_request_is_one_line_with_the_version_and_the_id() {
    let line = proto::encode(7, &Request::Hosts { hosts: vec![] });
    assert_eq!(line, r#"{"v":1,"id":7,"type":"hosts","hosts":[]}"#);
    let one = HostItem { alias: "web1".into(), source: Some("config".into()), ..HostItem::default() };
    assert_eq!(proto::encode(8, &Request::Hosts { hosts: vec![one] }), r#"{"v":1,"id":8,"type":"hosts","hosts":[{"alias":"web1","source":"config"}]}"#);
    let hello = proto::encode(1, &Request::Hello { sx_version: "0.6.0".into(), protocols: vec![1], transports: vec!["stdio".into()] });
    assert_eq!(hello, r#"{"v":1,"id":1,"type":"hello","sx_version":"0.6.0","protocols":[1],"transports":["stdio"]}"#);
}

#[test]
fn a_reply_is_read_and_unknown_fields_are_ignored() {
    let line = br#"{"v":1,"id":1,"type":"hello","protocol":1,"name":"inv","future":true}"#;
    let frame = proto::decode(line).unwrap();
    assert_eq!(
        frame,
        Frame {
            v: 1,
            id: 1,
            body: Reply::Hello(HelloReply { protocol: 1, name: "inv".into(), version: String::new(), caps: vec![], transports: vec![] })
        }
    );
    let error = proto::decode(br#"{"v":1,"id":2,"type":"error","code":"denied","message":"no"}"#).unwrap();
    assert_eq!(error.body, Reply::Error { code: ErrorCode::Denied, message: "no".into() });
}

#[test]
fn a_reply_that_is_not_valid_is_an_error() {
    assert!(proto::decode(b"not json").is_err());
    assert!(proto::decode(br#"{"v":1,"id":1,"type":"nonsense"}"#).is_err(), "an unknown type");
    assert!(proto::decode(br#"{"v":1,"type":"hosts","hosts":[]}"#).is_err(), "no id");
    assert!(proto::decode(br#"{"v":1,"id":1,"type":"hosts","hosts":[{"hostname":"x"}]}"#).is_err(), "a host needs an alias");
    let plain = proto::decode(br#"{"v":1,"id":1,"type":"hosts","hosts":[]}"#).unwrap();
    assert_eq!(plain.body, Reply::Hosts { hosts: vec![], stop: false }, "stop is false when it is missing");
    let stop = proto::decode(br#"{"v":1,"id":1,"type":"hosts","hosts":[],"stop":true}"#).unwrap();
    assert_eq!(stop.body, Reply::Hosts { hosts: vec![], stop: true });
}

#[test]
fn a_host_item_keeps_only_the_fields_it_has() {
    let item = HostItem { alias: "web1".into(), port: Some(22), ..HostItem::default() };
    assert_eq!(serde_json::to_string(&item).unwrap(), r#"{"alias":"web1","port":22}"#);
    let back: HostItem = serde_json::from_str(r#"{"alias":"db1","future":1}"#).unwrap();
    assert!(back.tags.is_empty() && back.hostname.is_none() && back.source.is_none());
}

#[test]
fn the_handshake_and_a_request_work_with_a_real_process() {
    let mut plugin = mock("ok");
    let input = HostItem { alias: "alpha".into(), ..HostItem::default() };
    let run = plugin.exchange(&[Request::Hosts { hosts: vec![input] }], SECS).unwrap();
    assert_eq!(run.hello.name, "mock");
    assert_eq!(run.hello.caps, ["hosts", "snippets", "profiles", "envs"]);
    let [Reply::Hosts { hosts, stop }] = run.replies.as_slice() else { panic!("{:?}", run.replies) };
    assert!(!stop);
    assert_eq!(hosts.len(), 2, "the list that was sent, and one more");
    assert_eq!(hosts[0].alias, "alpha");
    assert_eq!((hosts[1].alias.as_str(), hosts[1].port, hosts[1].tags.as_slice()), ("web1", Some(2222), ["prod".to_string()].as_slice()));
}

#[test]
fn a_run_with_no_request_is_only_the_handshake() {
    let run = mock("ok").exchange(&[], SECS).unwrap();
    assert_eq!(run.hello.name, "mock");
    assert!(run.replies.is_empty());
}

#[test]
fn an_error_reply_to_a_request_is_returned_to_the_caller() {
    let run = mock("hosts_error").exchange(&[Request::Hosts { hosts: vec![] }], SECS).unwrap();
    assert_eq!(run.replies, [Reply::Error { code: ErrorCode::Unsupported, message: "no hosts".into() }]);
}

#[test]
fn an_error_reply_to_hello_stops_the_run() {
    let err = mock("refuse").exchange(&[], SECS).unwrap_err();
    assert_eq!(err, PluginError::Plugin { code: ErrorCode::Denied, message: "no".into() });
}

#[test]
fn a_version_sx_does_not_know_is_refused() {
    assert_eq!(mock("bad_version").exchange(&[], SECS).unwrap_err(), PluginError::NoCommonVersion(99));
}

#[test]
fn bad_output_is_an_error_and_not_a_hang() {
    assert!(matches!(mock("bad_json").exchange(&[], SECS).unwrap_err(), PluginError::BadReply(_)));
    assert!(matches!(mock("wrong_id").exchange(&[], SECS).unwrap_err(), PluginError::BadReply(m) if m.contains("id")));
}

#[test]
fn a_line_over_the_limit_stops_the_run() {
    assert_eq!(mock("huge").exchange(&[], SECS).unwrap_err(), PluginError::LineTooLong);
}

#[test]
fn a_plugin_that_stops_early_is_reported() {
    assert_eq!(mock("crash").exchange(&[], SECS).unwrap_err(), PluginError::Closed);
}

#[test]
fn a_slow_plugin_is_stopped_at_the_timeout() {
    let start = Instant::now();
    let err = mock("slow").exchange(&[], Duration::from_millis(400)).unwrap_err();
    assert_eq!(err, PluginError::Timeout);
    assert!(start.elapsed() < Duration::from_secs(5), "the 30 second sleep must not be waited for");
}

#[test]
fn a_command_that_does_not_exist_is_a_spawn_error() {
    let mut plugin = StdioTransport::new("none", vec!["sx-no-such-program-4821".into()]);
    assert!(matches!(plugin.exchange(&[], SECS).unwrap_err(), PluginError::Spawn(_)));
    assert!(matches!(StdioTransport::new("empty", vec![]).exchange(&[], SECS).unwrap_err(), PluginError::Spawn(_)));
}

#[test]
fn stderr_is_kept_for_the_status_view_and_is_not_parsed() {
    let mut plugin = mock("stderr");
    plugin.exchange(&[], SECS).unwrap();
    assert!(plugin.stderr.contains("the plugin says hello on stderr"), "{:?}", plugin.stderr);
}

#[test]
fn lines_before_the_hello_reply_that_are_not_json_are_skipped() {
    // The test harness prints "running 1 test" first, and the mock adds a banner.
    assert_eq!(mock("noisy_stdout").exchange(&[Request::Hosts { hosts: vec![] }], SECS).unwrap().hello.name, "mock");
}

#[test]
fn the_plugin_gets_a_short_environment_and_its_own_name() {
    let mut plugin = mock("env");
    plugin.home = Some("/tmp/sx-home".into());
    let run = plugin.exchange(&[], SECS).unwrap();
    assert_eq!(run.hello.name, "mock", "SX_PLUGIN_NAME");
    assert_eq!(run.hello.version, "clean", "the rest of the environment of sx is not handed on");
    let env = plugin.child_env();
    assert!(env.contains(&("SX_PROTOCOL".to_string(), "1".to_string())));
    assert!(env.contains(&("SX_HOME".to_string(), "/tmp/sx-home".to_string())) || cfg!(windows));
    assert!(!env.iter().any(|(k, _)| k == "SSH_AUTH_SOCK"));
    plugin.pass_env = vec!["CARGO_MANIFEST_DIR".into()];
    assert!(plugin.child_env().iter().any(|(k, _)| k == "CARGO_MANIFEST_DIR"), "what the user lists is handed on");
    assert_eq!(plugin.exchange(&[], SECS).unwrap().hello.version, "leak");
}
