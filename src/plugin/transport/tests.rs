use std::time::{Duration, Instant};

use super::{PluginError, StdioTransport, Transport};
use crate::plugin::proto::{ErrorCode, HostItem, Reply, Request};
use crate::plugin::tests::mock;

const SECS: Duration = Duration::from_secs(10);

#[test]
fn the_handshake_and_a_request_work_with_a_real_process() {
    let mut plugin = mock("ok");
    let input = HostItem { alias: "alpha".into(), ..HostItem::default() };
    let run = plugin.exchange(&[Request::Hosts { hosts: vec![input] }], SECS).unwrap();
    assert_eq!(run.hello.name, "mock");
    assert_eq!(run.hello.caps, ["hosts", "snippets", "profiles", "envs", "hook.before_connect", "hook.after_disconnect"]);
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
