use std::time::{Duration, Instant};

use super::{PluginError, StdioTransport, Transport};
use crate::plugin::proto::{ErrorCode, HostItem, Reply, Request};
use crate::plugin::tests::mock;

const SECS: Duration = Duration::from_secs(10);

#[test]
fn the_handshake_and_a_request_work_with_a_real_process() {
    let mut plugin = mock("ok");
    let input = HostItem { alias: "alpha".into(), ..HostItem::default() };
    let run = plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![input] }], SECS).unwrap();
    assert_eq!(run.hello.name, "mock");
    assert_eq!(run.hello.caps, ["hosts", "snippets", "profiles", "envs", "hook.before_connect", "hook.after_disconnect"]);
    let [Reply::Sync { hosts: Some(hosts), stop, .. }] = run.replies.as_slice() else { panic!("{:?}", run.replies) };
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
    let run = mock("hosts_error").exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap();
    assert_eq!(run.replies, [Reply::Error { code: ErrorCode::Internal, message: "no hosts".into() }]);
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
    assert_eq!(mock("noisy_stdout").exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap().hello.name, "mock");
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

/// A plugin that stays running, as the user approved. Each test gives it a name of its own, so the
/// tests do not share a process.
fn persistent(mode: &str, name: &str) -> StdioTransport {
    let mut plugin = mock(mode);
    plugin.name = name.into();
    plugin.keep = true;
    plugin
}

/// Which process answered and how many requests it has served, from the last reply to `snippets`.
fn served(run: &super::Exchange) -> (String, u32) {
    let Some(Reply::Sync { snippets: Some(snippets), .. }) = run.replies.last() else { panic!("{:?}", run.replies) };
    let (pid, n) = snippets[0].content.split_once(':').unwrap();
    (pid.to_string(), n.parse().unwrap())
}

fn in_pool(name: &str) -> bool {
    let prefix = format!("{name}\0");
    super::pool().iter().any(|(k, _)| k.starts_with(&prefix))
}

#[test]
fn a_plugin_that_stays_running_answers_the_next_run_with_the_same_process() {
    let mut plugin = persistent("persistent", "stays");
    let first = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    let second = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }, Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    assert_eq!(second.0, first.0, "one process");
    assert_eq!((first.1, second.1), (1, 3));
    super::stop("stays");
    let third = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    assert_ne!(third.0, first.0, "a new process after stop");
    assert_eq!(third.1, 1);
    super::stop("stays");
    assert!(!in_pool("stays"));
}

#[test]
fn a_plugin_is_not_kept_unless_the_user_approved_it() {
    let mut plugin = persistent("persistent", "unapproved");
    plugin.keep = false;
    let first = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    let second = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    assert_ne!(first.0, second.0, "a new process for each run");
    assert_eq!((first.1, second.1), (1, 1));
    assert!(!in_pool("unapproved"));
}

#[test]
fn a_plugin_that_does_not_ask_to_stay_is_not_kept() {
    let mut plugin = mock("ok");
    plugin.name = "shy".into();
    plugin.keep = true;
    plugin.exchange(&[], SECS).unwrap();
    assert!(!in_pool("shy"));
}

#[test]
fn a_process_that_ended_between_two_runs_is_started_again() {
    let mut plugin = persistent("persistent_once", "dies");
    let first = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    let second = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    assert_ne!(first.0, second.0, "the first process had ended");
    assert_eq!(second.1, 1);
    super::stop("dies");
}

#[test]
fn a_request_that_times_out_ends_the_process() {
    let mut plugin = persistent("persistent_hang", "hangs");
    plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap();
    assert!(in_pool("hangs"));
    let start = Instant::now();
    assert_eq!(plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], Duration::from_millis(300)).unwrap_err(), PluginError::Timeout);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!in_pool("hangs"), "the process is gone");
}

#[test]
fn a_plugin_with_another_name_than_the_approved_one_is_refused() {
    let mut plugin = mock("other_name");
    plugin.expect_name = Some("mock".into());
    let err = plugin.exchange(&[], SECS).unwrap_err();
    assert_eq!(err, PluginError::Identity { expected: "mock".into(), got: "other".into() });
    assert!(err.to_string().contains("sx plugin enable"));
    let mut same = mock("ok");
    same.expect_name = Some("mock".into());
    assert!(same.exchange(&[], SECS).is_ok());
    assert!(mock("other_name").exchange(&[], SECS).is_ok(), "a plugin with nothing approved yet is not checked");
}

#[test]
fn a_plugin_that_chose_messagepack_gets_messages_with_a_length() {
    let mut plugin = mock("msgpack");
    let input = HostItem { alias: "alpha".into(), hostname: Some("10.0.0.1".into()), port: Some(2200), tags: vec!["t".into()], ..HostItem::default() };
    let run = plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![input] }], SECS).unwrap();
    assert_eq!(run.hello.encoding.as_deref(), Some("msgpack"));
    let [Reply::Sync { snippets: Some(snippets), hosts: Some(hosts), .. }] = run.replies.as_slice() else { panic!("{:?}", run.replies) };
    assert_eq!(snippets.len(), 2);
    assert_eq!((hosts[0].alias.as_str(), hosts[0].port, hosts[0].tags.as_slice()), ("alpha", Some(2200), ["t".to_string()].as_slice()));
    assert_eq!(hosts[1].alias, "web1");
}

#[test]
fn a_plugin_that_stays_running_keeps_the_encoding_it_chose() {
    let mut plugin = persistent("persistent_msgpack", "binary");
    let first = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    let second = served(&plugin.exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap());
    assert_eq!(first.0, second.0, "one process");
    assert_eq!((first.1, second.1), (1, 2));
    super::stop("binary");
}

#[test]
fn an_encoding_that_sx_did_not_offer_is_refused() {
    let err = mock("bad_encoding").exchange(&[], SECS).unwrap_err();
    assert!(matches!(&err, PluginError::BadReply(m) if m.contains("xml") && m.contains("json, msgpack")), "{err}");
}

#[test]
fn a_message_with_too_long_a_length_stops_the_run() {
    assert_eq!(mock("msgpack_huge").exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap_err(), PluginError::LineTooLong);
}

#[test]
fn a_plugin_that_names_no_encoding_uses_json() {
    let run = mock("ok").exchange(&[Request::Sync { fresh: false, hosts: vec![] }], SECS).unwrap();
    assert_eq!(run.hello.encoding, None);
}
