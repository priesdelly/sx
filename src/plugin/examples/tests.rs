use std::time::Duration;

use super::{EXAMPLES, Example, find, languages, transports};
use crate::plugin::hosts;
use crate::plugin::proto::{HostItem, Reply, Request};
use crate::plugin::transport::{StdioTransport, Transport};

#[test]
fn every_example_is_found_by_its_language() {
    assert_eq!(languages(), ["python", "node"]);
    assert_eq!(transports(), ["stdio", "websocket"]);
    for e in &EXAMPLES {
        assert_eq!(find(e.language, Some(e.transport)).unwrap().dir(), e.dir());
        assert!(e.dir().join("README.md").exists(), "{} {} is a folder of the repository", e.language, e.transport);
        assert!(e.files.iter().any(|(_, text)| text.contains("sx plugin add")), "{} tells how to add it", e.language);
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
        assert!(e.files.iter().any(|(_, text)| text.contains("sx plugin add --url")), "{language} tells how to add it");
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
        // The example uses the SDK of the repository: `pnpm install` in the example, after a build of the SDK.
        _ => {
            e.dir().join("node_modules").join("sx-plugin-sdk").join("dist").join("index.js").exists()
                && output("node").is_some_and(|o| {
                    let text = String::from_utf8_lossy(&o.stdout).trim().trim_start_matches('v').to_string();
                    let mut parts = text.split('.').filter_map(|p| p.parse::<u32>().ok());
                    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
                    major >= 24 || (major == 23 && minor >= 6) || (major == 22 && minor >= 18)
                })
        }
    }
}

fn ask(e: &Example, requests: &[Request]) -> crate::plugin::transport::Exchange {
    let mut t = StdioTransport::new("example.test", (e.command)(&e.dir()));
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
        let run = ask(e, &[Request::Sync { fresh: false, hosts: vec![item("alpha"), item("beta")] }]);
        assert!(run.hello.name.starts_with("example."), "{}", run.hello.name);
        assert!(crate::plugin::spec::check_plugin_id(&run.hello.name).is_ok());
        assert!(run.hello.caps.contains(&"snippets".to_string()) && run.hello.caps.contains(&"hosts".to_string()));
        let Reply::Sync { hosts: Some(list), stop, snippets: Some(snippets), .. } = &run.replies[0] else {
            panic!("{}: {:?}", e.language, run.replies[0])
        };
        assert_eq!(snippets.len(), 1, "{}", e.language);
        assert_eq!(snippets[0].name, "example-hello");
        assert_eq!(
            snippets[0].content,
            "alias hello='echo hello from the example plugin'
"
        );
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
        let run = ask(e, &[Request::Sync { fresh: false, hosts: vec![item("alpha"), item("example1")] }]);
        let Reply::Sync { hosts: Some(list), .. } = &run.replies[0] else { panic!() };
        assert_eq!(list.iter().filter(|h| h.alias == "example1").count(), 1, "{}", e.language);
    }
}

#[test]
fn every_example_has_a_readme_that_says_how_to_add_it() {
    for e in &EXAMPLES {
        let (_, text) = e.files.iter().find(|(n, _)| *n == "README.md").unwrap_or_else(|| panic!("{} {} has a README", e.language, e.transport));
        let add = if e.url.is_some() { "sx plugin add --url ws://127.0.0.1:8765" } else { "sx plugin add -- " };
        assert!(text.contains(add) && !text.contains("sx plugin enable"), "{} {}", e.language, e.transport);
        assert_eq!(text.contains("--token"), e.url.is_some(), "only a server has a token");
    }
}

/// The Node SDK in `sdk/node` talks to the real transport, in JSON and in MessagePack. It needs the
/// dev dependencies of the SDK (`npm install` in `sdk/node`), and the test is skipped without them.
#[test]
fn the_node_sdk_answers_sx_in_json_and_in_msgpack() {
    let sdk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sdk").join("node");
    let node = find("node", None).unwrap();
    if !usable(node) || !sdk.join("node_modules").join("@msgpack").exists() {
        return;
    }
    let fixture = sdk.join("test").join("fixtures").join("plugin.ts").display().to_string();
    for mode in [None, Some("msgpack")] {
        let mut argv = vec!["node".to_string(), fixture.clone()];
        argv.extend(mode.map(String::from));
        let mut t = StdioTransport::new("test.plugin", argv);
        let requests = [
            Request::Sync { fresh: true, hosts: vec![item("alpha")] },
            Request::BeforeConnect { host: "bad".into(), hostname: None, user: None, port: None, env: None, source: None },
            Request::AfterDisconnect { host: "alpha".into(), exit_code: 0, duration_ms: 5 },
        ];
        let run = t.exchange(&requests, Duration::from_secs(30)).unwrap_or_else(|e| panic!("{mode:?}: {e} {}", t.stderr()));
        assert_eq!(run.hello.name, "test.plugin", "{mode:?}");
        assert_eq!(run.hello.caps, ["hosts", "snippets", "hook.before_connect"], "{mode:?}");
        let Reply::Sync { hosts: Some(list), snippets: Some(snippets), .. } = &run.replies[0] else { panic!("{mode:?}: {:?}", run.replies[0]) };
        assert_eq!(list.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["alpha", "added"], "{mode:?}");
        assert_eq!(list[1].hostname.as_deref(), Some("fresh"), "{mode:?}: fresh reaches the plugin");
        assert_eq!(snippets[0].name, "hello");
        assert!(
            matches!(&run.replies[1], Reply::BeforeConnect { action: crate::plugin::proto::HookAction::Block, reason, .. } if reason == "no"),
            "{mode:?}"
        );
        // The fixture has no after_disconnect handler, so the SDK refuses it as the guide says.
        assert!(matches!(&run.replies[2], Reply::Error { code: crate::plugin::proto::ErrorCode::Unsupported, .. }), "{mode:?}: {:?}", run.replies[2]);
    }
}
