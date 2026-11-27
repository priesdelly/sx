use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::Message;
use tungstenite::handshake::server::{Request as Handshake, Response};

use super::WebSocketTransport;
use crate::plugin::proto::{HostItem, Reply, Request};
use crate::plugin::spec::{check_token_env, check_url};
use crate::plugin::transport::{PluginError, Transport};

const SECS: Duration = Duration::from_secs(10);

/// What the server of a test does.
#[derive(Clone, Copy, PartialEq)]
enum Behave {
    Ok,
    /// Reads the requests and never answers.
    Silent,
    /// Answers with the wrong id.
    WrongId,
    /// Closes the connection after hello.
    CloseAfterHello,
    /// Answers with a binary frame.
    Binary,
    /// Answers hello with another name.
    OtherName,
    /// Chooses MessagePack, and reads and answers with binary frames.
    Msgpack,
    /// Chooses MessagePack and then answers with a text frame.
    MsgpackTextFrame,
}

struct Server {
    url: String,
    /// The `Authorization` header of the request that opened the last connection.
    auth: Arc<Mutex<Option<String>>>,
    _thread: JoinHandle<()>,
}

/// A WebSocket server on this machine that talks as a plugin does.
#[allow(clippy::result_large_err)]
fn serve(behave: Behave) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://127.0.0.1:{}/plugin", listener.local_addr().unwrap().port());
    let auth = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&auth);
    let thread = std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let seen = Arc::clone(&seen);
            let callback = move |request: &Handshake, response: Response| {
                *seen.lock().unwrap() = request.headers().get("authorization").and_then(|v| v.to_str().ok()).map(String::from);
                Ok(response)
            };
            let Ok(mut socket) = tungstenite::accept_hdr(stream, callback) else { continue };
            while let Ok(message) = socket.read() {
                let msg = match message {
                    Message::Text(text) => serde_json::from_str::<Value>(text.as_str()).ok(),
                    Message::Binary(bytes) => rmp_serde::from_slice::<Value>(&bytes).ok(),
                    _ => None,
                };
                let Some(msg) = msg else { continue };
                let id = msg["id"].as_u64().unwrap_or(0);
                let reply_id = if behave == Behave::WrongId { id + 40 } else { id };
                let body = match msg["type"].as_str().unwrap_or("") {
                    "hello" => json!({"type": "hello", "protocol": 1, "name": if behave == Behave::OtherName { "other" } else { "socket" }, "version": "1.0.0", "caps": ["hosts", "snippets"], "transports": ["websocket"], "encoding": if matches!(behave, Behave::Msgpack | Behave::MsgpackTextFrame) { json!("msgpack") } else { Value::Null }}),
                    "hosts" => {
                        let mut list = msg["hosts"].as_array().cloned().unwrap_or_default();
                        list.push(json!({"alias": "ws1", "hostname": "10.9.9.9", "tags": ["socket"]}));
                        json!({"type": "hosts", "hosts": list})
                    }
                    "snippets" => json!({"type": "snippets", "snippets": [{"name": "hi", "content": "alias hi='echo hi'\n"}]}),
                    _ => json!({"type": "error", "code": "unsupported", "message": "unknown request"}),
                };
                match behave {
                    Behave::Silent if msg["type"] != "hello" => continue,
                    Behave::CloseAfterHello if msg["type"] != "hello" => {
                        let _ = socket.close(None);
                        break;
                    }
                    Behave::Binary if msg["type"] != "hello" => {
                        let _ = socket.send(Message::binary(vec![1, 2, 3]));
                        continue;
                    }
                    _ => {}
                }
                let mut body = body;
                body["v"] = json!(1);
                body["id"] = json!(reply_id);
                if body["encoding"].is_null() {
                    body.as_object_mut().unwrap().remove("encoding");
                }
                let binary = behave == Behave::Msgpack && msg["type"] != "hello";
                let message = if binary { Message::binary(rmp_serde::to_vec_named(&body).unwrap()) } else { Message::text(body.to_string()) };
                if socket.send(message).is_err() {
                    break;
                }
            }
        }
    });
    Server { url, auth, _thread: thread }
}

fn plugin(url: &str) -> WebSocketTransport {
    WebSocketTransport { name: "socket".into(), url: url.into(), token_env: None, expect_name: None, approved: true }
}

fn item(alias: &str) -> HostItem {
    HostItem { alias: alias.into(), ..HostItem::default() }
}

#[test]
fn the_handshake_and_the_requests_work_over_a_socket() {
    let server = serve(Behave::Ok);
    let run = plugin(&server.url).exchange(&[Request::Snippets {}, Request::Hosts { hosts: vec![item("alpha")] }], SECS).unwrap();
    assert_eq!((run.hello.name.as_str(), run.hello.transports.as_slice()), ("socket", ["websocket".to_string()].as_slice()));
    let [Reply::Snippets { snippets }, Reply::Hosts { hosts, .. }] = run.replies.as_slice() else { panic!("{:?}", run.replies) };
    assert_eq!(snippets[0].name, "hi");
    assert_eq!(hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["alpha", "ws1"]);
    assert_eq!(hosts[1].tags, ["socket"]);
}

#[test]
fn a_run_with_no_request_is_only_the_handshake() {
    let server = serve(Behave::Ok);
    assert!(plugin(&server.url).exchange(&[], SECS).unwrap().replies.is_empty());
}

#[test]
fn each_run_opens_a_new_connection() {
    let server = serve(Behave::Ok);
    let mut p = plugin(&server.url);
    assert!(p.exchange(&[Request::Snippets {}], SECS).is_ok());
    assert!(p.exchange(&[Request::Snippets {}], SECS).is_ok());
}

#[test]
fn the_token_goes_in_a_header_and_never_in_the_url() {
    let server = serve(Behave::Ok);
    let mut p = plugin(&server.url);
    unsafe { std::env::set_var("SX_TEST_WS_TOKEN", "s3cret") };
    p.token_env = Some("SX_TEST_WS_TOKEN".into());
    p.exchange(&[], SECS).unwrap();
    assert_eq!(server.auth.lock().unwrap().as_deref(), Some("Bearer s3cret"));
    p.token_env = Some("SX_TEST_WS_NO_SUCH_TOKEN".into());
    let err = p.exchange(&[], SECS).unwrap_err();
    assert!(matches!(&err, PluginError::Connect(m) if m.contains("SX_TEST_WS_NO_SUCH_TOKEN")), "{err}");
    let none = serve(Behave::Ok);
    plugin(&none.url).exchange(&[], SECS).unwrap();
    assert_eq!(*none.auth.lock().unwrap(), None, "no token, no header");
}

#[test]
fn a_server_that_does_not_answer_times_out() {
    let server = serve(Behave::Silent);
    let start = Instant::now();
    let err = plugin(&server.url).exchange(&[Request::Snippets {}], Duration::from_millis(300)).unwrap_err();
    assert_eq!(err, PluginError::Timeout);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn bad_answers_are_errors() {
    assert!(matches!(plugin(&serve(Behave::WrongId).url).exchange(&[], SECS).unwrap_err(), PluginError::BadReply(m) if m.contains("id")));
    assert_eq!(plugin(&serve(Behave::CloseAfterHello).url).exchange(&[Request::Snippets {}], SECS).unwrap_err(), PluginError::Closed);
    assert!(matches!(plugin(&serve(Behave::Binary).url).exchange(&[Request::Snippets {}], SECS).unwrap_err(), PluginError::BadReply(m) if m.contains("binary")));
}

#[test]
fn a_server_that_is_not_there_is_a_connect_error() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let err = plugin(&format!("ws://127.0.0.1:{port}")).exchange(&[], SECS).unwrap_err();
    assert!(matches!(err, PluginError::Connect(_)), "{err}");
    assert!(err.to_string().contains("cannot connect to the plugin"));
}

#[test]
fn a_name_that_the_user_did_not_approve_is_refused() {
    let server = serve(Behave::OtherName);
    let mut p = plugin(&server.url);
    p.expect_name = Some("socket".into());
    assert_eq!(p.exchange(&[], SECS).unwrap_err(), PluginError::Identity { expected: "socket".into(), got: "other".into() });
    p.expect_name = None;
    assert!(p.exchange(&[], SECS).is_ok());
}

#[test]
fn a_url_that_the_user_did_not_approve_is_not_used() {
    let server = serve(Behave::Ok);
    let mut p = plugin(&server.url);
    p.approved = false;
    let err = p.exchange(&[], SECS).unwrap_err();
    assert!(matches!(&err, PluginError::Changed(m) if m.contains("sx plugin enable socket")), "{err}");
}

#[test]
fn only_a_safe_url_is_accepted() {
    for ok in ["wss://plugins.example.com/sx", "wss://10.0.0.5:8443", "ws://localhost:9000", "ws://127.0.0.1:9000/x", "ws://[::1]:9000"] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for (bad, why) in [
        ("ws://plugins.example.com", "this machine only"),
        ("http://localhost", "must start with"),
        ("https://example.com", "must start with"),
        ("wss://user:pw@example.com", "user name"),
        ("wss://", "not valid"),
        ("wss://a b.example.com", "not valid"),
        ("example.com", "must start with"),
    ] {
        let err = check_url(bad).unwrap_err();
        assert!(err.contains(why), "{bad}: {err}");
    }
    assert!(check_token_env("PLUGIN_TOKEN").is_ok() && check_token_env("1X").is_err() && check_token_env("A-B").is_err() && check_token_env("").is_err());
}

#[test]
fn a_plain_ws_url_to_another_machine_is_refused_when_connecting_too() {
    let err = plugin("ws://plugins.example.com/sx").exchange(&[], SECS).unwrap_err();
    assert!(matches!(&err, PluginError::Connect(m) if m.contains("this machine only")), "{err}");
}

#[test]
fn a_wss_client_that_meets_a_server_without_tls_gets_an_error_and_not_a_hang() {
    let server = serve(Behave::Ok);
    let url = server.url.replacen("ws://", "wss://", 1);
    let start = Instant::now();
    let err = plugin(&url).exchange(&[], Duration::from_secs(3)).unwrap_err();
    assert!(matches!(err, PluginError::Connect(_) | PluginError::Timeout | PluginError::Io(_)), "{err}");
    assert!(start.elapsed() < Duration::from_secs(8));
}

#[test]
fn a_plugin_that_chose_messagepack_gets_binary_frames() {
    let server = serve(Behave::Msgpack);
    let input = HostItem { alias: "alpha".into(), port: Some(2200), ..HostItem::default() };
    let run = plugin(&server.url).exchange(&[Request::Snippets {}, Request::Hosts { hosts: vec![input] }], SECS).unwrap();
    assert_eq!(run.hello.encoding.as_deref(), Some("msgpack"));
    let [Reply::Snippets { snippets }, Reply::Hosts { hosts, .. }] = run.replies.as_slice() else { panic!("{:?}", run.replies) };
    assert_eq!(snippets[0].name, "hi");
    assert_eq!((hosts[0].alias.as_str(), hosts[0].port), ("alpha", Some(2200)));
}

#[test]
fn a_text_frame_after_the_plugin_chose_messagepack_is_an_error() {
    let server = serve(Behave::MsgpackTextFrame);
    let err = plugin(&server.url).exchange(&[Request::Snippets {}], SECS).unwrap_err();
    assert!(matches!(&err, PluginError::BadReply(m) if m.contains("text frame")), "{err}");
}
