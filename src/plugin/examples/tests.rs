use std::time::Duration;

use super::{EXAMPLES, Example, find, init, languages, transports};
use crate::plugin::hosts;
use crate::plugin::proto::{HostItem, Reply, Request};
use crate::plugin::transport::{StdioTransport, Transport};

#[test]
fn every_example_is_found_by_its_language() {
    assert_eq!(languages(), ["python", "node"]);
    assert_eq!(transports(), ["stdio", "websocket"]);
    for e in &EXAMPLES {
        assert_eq!(find(e.language, Some(e.transport)).unwrap().folder, e.folder);
        assert!(e.files.iter().any(|(_, text)| text.contains("sx plugin add example")), "{} tells how to add it", e.language);
    }
    assert!(find("bash", None).unwrap_err().contains("python, node"));
    assert!(find("node", Some("http")).unwrap_err().contains("stdio, websocket"));
    assert_eq!(find("node", None).unwrap().transport, "stdio", "stdio is the default");
}

#[test]
fn an_example_is_a_project_of_its_language() {
    let names = |language: &str| find(language, None).unwrap().files.iter().map(|(n, _)| *n).collect::<Vec<_>>();
    assert!(names("python").contains(&"pyproject.toml") && names("python").contains(&"uv.lock"), "a uv project");
    assert!(names("node").contains(&"package.json") && names("node").contains(&"src/index.ts"), "a TypeScript project");
    let (_, package) = find("node", None).unwrap().files.iter().find(|(n, _)| *n == "package.json").unwrap();
    assert!(package.contains(r#""type": "module""#), "ES modules, not CommonJS");
    assert!(package.contains(r#""main": "src/index.ts""#), "the entry point is named");
    for (name, text) in find("node", None).unwrap().files {
        assert!(!text.contains("require(") && !text.contains("module.exports"), "{name} has no CommonJS");
    }
}

#[test]
fn a_server_example_has_a_url_and_a_command_that_starts_the_server() {
    let folder = std::path::Path::new("project");
    for language in ["python", "node"] {
        let e = find(language, Some("websocket")).unwrap();
        assert_eq!(e.url, Some("ws://127.0.0.1:8765"), "{language}");
        assert!(crate::plugin::spec::check_url(e.url.unwrap()).is_ok(), "{language} is a URL that sx accepts");
        assert!(e.files.iter().any(|(_, text)| text.contains("sx plugin add example --url")), "{language} tells how to add it");
        assert!(e.files.iter().all(|(_, text)| !text.contains("require(") && !text.contains("module.exports")), "{language} has no CommonJS");
        assert!(!(e.command)(folder).is_empty());
    }
    let (_, lock) = find("python", Some("websocket")).unwrap().files.iter().find(|(n, _)| *n == "uv.lock").unwrap();
    assert!(lock.contains("websockets"), "the lock file has the dependency");
    let (_, package) = find("node", Some("websocket")).unwrap().files.iter().find(|(n, _)| *n == "package.json").unwrap();
    assert!(package.contains(r#""type": "module""#) && package.contains(r#""ws""#));
    for e in EXAMPLES.iter().filter(|e| e.transport == "websocket") {
        assert!(e.url.is_some());
    }
    assert!(find("python", None).unwrap().url.is_none() && find("node", None).unwrap().url.is_none());
}

#[test]
fn init_writes_the_project_and_never_replaces_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = init("node", None, dir.path()).unwrap();
    assert_eq!(folder, dir.path().join("example-plugin-node"));
    for (name, text) in find("node", None).unwrap().files {
        assert_eq!(&std::fs::read_to_string(folder.join(name)).unwrap(), text, "{name}");
    }
    let mine = folder.join("src").join("index.ts");
    std::fs::write(&mine, "mine").unwrap();
    assert!(init("node", None, dir.path()).unwrap_err().contains("exists"));
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
    assert!(init("bash", None, dir.path()).is_err());
}

#[test]
fn init_writes_nothing_when_one_file_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("example-plugin-python");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("main.py"), "mine").unwrap();
    assert!(init("python", None, dir.path()).is_err());
    assert!(!folder.join("pyproject.toml").exists(), "no half-written project");
}

#[test]
fn the_command_starts_the_program_of_the_language() {
    let folder = std::path::Path::new("project");
    let python = (find("python", None).unwrap().command)(folder);
    assert_eq!(&python[..3], ["uv", "run", "--directory"]);
    assert_eq!(python[4], "main.py");
    let node = (find("node", None).unwrap().command)(folder);
    assert_eq!(node[0], "node");
    assert!(node[1].ends_with("index.ts"));
}

/// Says if the program that the example needs is there, for the tests that run it.
fn usable(e: &Example) -> bool {
    let output = |program: &str| std::process::Command::new(program).arg("--version").stdin(std::process::Stdio::null()).output().ok().filter(|o| o.status.success());
    match e.language {
        "python" => output("uv").is_some(),
        // Node runs a TypeScript file as it is from 22.18, and from 23.6.
        _ => output("node").is_some_and(|o| {
            let text = String::from_utf8_lossy(&o.stdout).trim().trim_start_matches('v').to_string();
            let mut parts = text.split('.').filter_map(|p| p.parse::<u32>().ok());
            let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
            major >= 24 || (major == 23 && minor >= 6) || (major == 22 && minor >= 18)
        }),
    }
}

fn ask(e: &Example, requests: &[Request]) -> crate::plugin::transport::Exchange {
    let dir = tempfile::tempdir().unwrap();
    let folder = init(e.language, Some(e.transport), dir.path()).unwrap();
    let mut t = StdioTransport::new("example", (e.command)(&folder));
    // A first run of uv makes its environment, so it gets more time.
    t.exchange(requests, Duration::from_secs(60)).unwrap_or_else(|err| panic!("{}: {err} {}", e.language, t.stderr()))
}

fn item(alias: &str) -> HostItem {
    HostItem { alias: alias.into(), hostname: Some("10.0.0.1".into()), ..HostItem::default() }
}

#[test]
fn the_examples_work() {
    for e in EXAMPLES.iter().filter(|e| e.url.is_none()) {
        if !usable(e) {
            continue;
        }
        let run = ask(e, &[Request::Snippets {}, Request::Hosts { hosts: vec![item("alpha"), item("beta")] }]);
        assert_eq!(run.hello.name, "example");
        assert!(run.hello.caps.contains(&"snippets".to_string()) && run.hello.caps.contains(&"hosts".to_string()));
        match &run.replies[0] {
            Reply::Snippets { snippets } => {
                assert_eq!(snippets.len(), 1, "{}", e.language);
                assert_eq!(snippets[0].name, "example-hello");
                assert_eq!(snippets[0].content, "alias hello='echo hello from the example plugin'\n");
            }
            other => panic!("{}: {other:?}", e.language),
        }
        let Reply::Hosts { hosts: list, stop } = &run.replies[1] else { panic!("{}: {:?}", e.language, run.replies[1]) };
        let aliases: Vec<&str> = list.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(aliases, ["alpha", "beta", "example1"], "{}: the hosts it got come back, and its own is added", e.language);
        assert!(!stop);
        assert!(list.iter().all(hosts::valid), "sx takes every host");
        assert_eq!(list[2].tags, ["example"]);
        assert_eq!(list[0].hostname.as_deref(), Some("10.0.0.1"), "a host it got keeps its fields");
    }
}

#[test]
fn a_second_run_does_not_add_the_host_twice() {
    for e in EXAMPLES.iter().filter(|e| e.url.is_none() && usable(e)) {
        let run = ask(e, &[Request::Hosts { hosts: vec![item("alpha"), item("example1")] }]);
        let Reply::Hosts { hosts: list, .. } = &run.replies[0] else { panic!() };
        assert_eq!(list.iter().filter(|h| h.alias == "example1").count(), 1, "{}", e.language);
    }
}

#[test]
fn every_example_has_a_readme_that_says_how_to_add_it() {
    for e in &EXAMPLES {
        let (_, text) = e.files.iter().find(|(n, _)| *n == "README.md").unwrap_or_else(|| panic!("{} {} has a README", e.language, e.transport));
        let add = if e.url.is_some() { "sx plugin add example --url ws://127.0.0.1:8765" } else { "sx plugin add example -- " };
        assert!(text.contains(add) && text.contains("sx plugin enable example"), "{} {}", e.language, e.transport);
        assert!(text.contains(&format!("sx plugin init {} ", e.language)) || text.contains(&format!("sx plugin init {}` ", e.language)), "{} {} names its init command", e.language, e.transport);
        assert_eq!(text.contains("--token-env"), e.url.is_some(), "only a server has a token");
    }
}
