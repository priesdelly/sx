use std::time::Duration;

use super::transport::StdioTransport;

/// A plugin for the tests is this test binary, started again to run `mock_child`. The test is a
/// plugin when `SX_MOCK_PLUGIN` names a behaviour, and it does nothing in a normal run. A mode
/// makes the plugin slow, broken or rude, so a test can check what sx does with it.
#[test]
fn mock_child() {
    use std::io::{BufRead, Write};

    use serde_json::{Value, json};

    // After hello, a plugin in a `msgpack` mode reads and writes MessagePack with a 4-byte length.
    static BINARY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn binary() -> bool {
        BINARY.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn reply(id: u64, mut body: Value) {
        body["v"] = json!(1);
        body["id"] = json!(id);
        let mut out = std::io::stdout().lock();
        if binary() {
            let bytes = rmp_serde::to_vec_named(&body).unwrap();
            let _ = out.write_all(&(bytes.len() as u32).to_be_bytes());
            let _ = out.write_all(&bytes);
        } else {
            let _ = writeln!(out, "{body}");
        }
        let _ = out.flush();
    }
    fn next_message(input: &mut impl BufRead) -> Option<Value> {
        loop {
            if binary() {
                let mut length = [0u8; 4];
                input.read_exact(&mut length).ok()?;
                let mut body = vec![0u8; u32::from_be_bytes(length) as usize];
                input.read_exact(&mut body).ok()?;
                return rmp_serde::from_slice(&body).ok();
            }
            let mut line = String::new();
            if input.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if let Ok(msg) = serde_json::from_str(&line) {
                return Some(msg);
            }
        }
    }
    fn hello(id: u64, protocol: u64, name: &str, version: &str) {
        let mode = std::env::var("SX_MOCK_PLUGIN").unwrap_or_default();
        let mut caps = vec!["hosts", "snippets", "profiles", "envs", "hook.before_connect", "hook.after_disconnect"];
        if mode.starts_with("persistent") {
            caps.push("session.persistent");
        }
        let name = if mode == "other_name" { "other" } else { name };
        let mut body = json!({"type": "hello", "protocol": protocol, "name": name, "version": version, "caps": caps, "transports": ["stdio"]});
        if mode == "bad_encoding" {
            body["encoding"] = json!("xml");
        }
        if mode.contains("msgpack") {
            body["encoding"] = json!("msgpack");
        }
        reply(id, body);
        if mode.contains("msgpack") {
            BINARY.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    let Ok(mode) = std::env::var("SX_MOCK_PLUGIN") else { return };
    match mode.as_str() {
        "slow" => std::thread::sleep(Duration::from_secs(30)),
        "bad_json" => println!("{{ this is not json }}"),
        "huge" => println!("{}", "a".repeat(5 * 1024 * 1024)),
        "noisy_stdout" => println!("a banner that is not JSON"),
        _ => {}
    }
    let mut served = 0;
    let mut input = std::io::stdin().lock();
    while let Some(msg) = next_message(&mut input) {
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
            ("before_connect", "hook_error") => reply(id, json!({"type": "error", "code": "internal", "message": "no hook"})),
            ("before_connect", mode) => {
                let (action, reason, args) = match mode {
                    "hook_block" => ("block", format!("host {} is frozen", msg["host"].as_str().unwrap_or("")), json!([])),
                    "hook_args" => ("allow", String::new(), json!(["-o", "ServerAliveInterval=30", "-J", "jump"])),
                    "hook_bad_args" => ("allow", String::new(), json!(["-o", "ProxyCommand=sh -c x"])),
                    _ => ("allow", String::new(), json!([])),
                };
                reply(id, json!({"type": "before_connect", "action": action, "reason": reason, "ssh_args": args}));
            }
            ("after_disconnect", _) => reply(id, json!({"type": "after_disconnect"})),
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
            ("snippets", "msgpack_huge") => {
                // A length that is over the limit.
                let mut out = std::io::stdout().lock();
                let _ = out.write_all(&u32::MAX.to_be_bytes());
                let _ = out.flush();
            }
            ("snippets", "persistent" | "persistent_once" | "persistent_hang" | "persistent_msgpack") => {
                // The content tells which process answered and how many requests it has served.
                served += 1;
                if mode == "persistent_hang" && served > 1 {
                    std::thread::sleep(Duration::from_secs(30));
                }
                reply(id, json!({"type": "snippets", "snippets": [{"name": "pid", "content": format!("{}:{served}", std::process::id())}]}));
                if mode == "persistent_once" {
                    std::process::exit(0);
                }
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
pub(crate) fn mock(mode: &str) -> StdioTransport {
    let exe = std::env::current_exe().unwrap().display().to_string();
    let argv = ["plugin::tests::mock_child", "--exact", "--nocapture", "-q"].map(String::from);
    let mut plugin = StdioTransport::new("mock", std::iter::once(exe).chain(argv).collect());
    plugin.extra_env.push(("SX_MOCK_PLUGIN".into(), mode.into()));
    plugin
}
