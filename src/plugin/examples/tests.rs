use std::time::Duration;

use super::{EXAMPLES, Example, find, init, languages};
use crate::plugin::hosts;
use crate::plugin::proto::{HostItem, Reply, Request};
use crate::plugin::transport::{StdioTransport, Transport};

#[test]
fn every_example_is_found_by_its_language() {
    assert_eq!(languages(), ["bash", "python", "node"]);
    for e in &EXAMPLES {
        assert_eq!(find(e.language).unwrap(), e);
        assert!(e.text.contains("sx plugin add example"), "{} tells how to add it", e.file);
    }
    assert!(find("cobol").unwrap_err().contains("bash, python, node"));
}

#[test]
fn init_writes_the_file_and_never_replaces_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = init("python", dir.path()).unwrap();
    assert_eq!(path, dir.path().join("example-plugin.py"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), find("python").unwrap().text);
    std::fs::write(&path, "mine").unwrap();
    assert!(init("python", dir.path()).unwrap_err().contains("exists"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
    assert!(init("cobol", dir.path()).is_err());
}

/// Says if a program runs, for the tests that need an interpreter.
fn runs(program: &str, arg: &str) -> bool {
    std::process::Command::new(program).arg(arg).stdin(std::process::Stdio::null()).output().is_ok_and(|o| o.status.success())
}

fn transport(e: &Example, dir: &std::path::Path) -> StdioTransport {
    let file = init(e.language, dir).unwrap();
    StdioTransport::new("example", vec![e.runner.to_string(), file.display().to_string()])
}

fn ask(e: &Example, requests: &[Request]) -> crate::plugin::transport::Exchange {
    let dir = tempfile::tempdir().unwrap();
    let mut t = transport(e, dir.path());
    t.exchange(requests, Duration::from_secs(20)).unwrap_or_else(|err| panic!("{}: {err} {}", e.language, t.stderr()))
}

fn item(alias: &str) -> HostItem {
    HostItem { alias: alias.into(), hostname: Some("10.0.0.1".into()), ..HostItem::default() }
}

/// The checks that every example must pass, when its interpreter is there.
fn check(e: &Example, gives_hosts: bool) {
    let run = ask(e, &[Request::Snippets {}, Request::Hosts { hosts: vec![item("alpha"), item("beta")] }]);
    assert_eq!(run.hello.name, "example");
    assert!(run.hello.caps.contains(&"snippets".to_string()));
    match &run.replies[0] {
        Reply::Snippets { snippets } => {
            assert_eq!(snippets.len(), 1, "{}", e.language);
            assert_eq!(snippets[0].name, "example-hello");
            assert_eq!(snippets[0].content, "alias hello='echo hello from the example plugin'\n");
        }
        other => panic!("{}: {other:?}", e.language),
    }
    if gives_hosts {
        assert!(run.hello.caps.contains(&"hosts".to_string()));
        let Reply::Hosts { hosts: list, stop } = &run.replies[1] else { panic!("{}: {:?}", e.language, run.replies[1]) };
        let aliases: Vec<&str> = list.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(aliases, ["alpha", "beta", "example1"], "{}: the hosts it got come back, and its own is added", e.language);
        assert!(!stop);
        assert!(list.iter().all(hosts::valid), "sx takes every host");
        assert_eq!(list[2].tags, ["example"]);
        assert_eq!(list[0].hostname.as_deref(), Some("10.0.0.1"), "a host it got keeps its fields");
    } else {
        assert!(!run.hello.caps.contains(&"hosts".to_string()), "{} offers snippets only", e.language);
        assert!(matches!(&run.replies[1], Reply::Error { .. }), "and it says so when asked for hosts");
    }
}

#[test]
fn the_bash_example_works() {
    let _lock = crate::tests::testutil::bash_lock();
    if crate::tests::testutil::bash().arg("--version").output().is_err() {
        return;
    }
    check(find("bash").unwrap(), false);
}

#[test]
fn the_python_example_works() {
    let e = find("python").unwrap();
    if !runs(e.runner, "--version") {
        return;
    }
    check(e, true);
}

#[test]
fn the_node_example_works() {
    let e = find("node").unwrap();
    if !runs(e.runner, "--version") {
        return;
    }
    check(e, true);
}

#[test]
fn a_second_run_of_the_python_example_does_not_add_the_host_twice() {
    let e = find("python").unwrap();
    if !runs(e.runner, "--version") {
        return;
    }
    let run = ask(e, &[Request::Hosts { hosts: vec![item("alpha"), item("example1")] }]);
    let Reply::Hosts { hosts: list, .. } = &run.replies[0] else { panic!() };
    assert_eq!(list.iter().filter(|h| h.alias == "example1").count(), 1);
}
