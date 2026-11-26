//! The messages sx and a plugin send each other.
//!
//! One message is one line of JSON: `{"v":1,"id":N,"type":"...", ...}`. The line is the frame, so the
//! same messages can later travel over another transport (a socket, HTTP) without a change. The
//! guide for plugin authors is `docs/plugins.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The version of the message format. A plugin and sx talk the highest version that both know.
pub const PROTO_VERSION: u32 = 1;

/// The versions of the message format this sx understands.
pub const PROTOCOLS: &[u32] = &[PROTO_VERSION];

/// The longest line, in bytes, that sx reads from a plugin.
pub const MAX_LINE: usize = 4 * 1024 * 1024;

/// How much of what a plugin writes on stderr sx keeps for the status view.
pub const MAX_STDERR: usize = 64 * 1024;

/// The capabilities that this sx can use. A plugin may offer others, and sx ignores them.
pub const KNOWN_CAPS: &[&str] = &["hosts"];

/// The only transport that exists today.
pub const TRANSPORT_STDIO: &str = "stdio";

/// One message with its header. The body is flattened, so `type` and the body fields sit next to
/// `v` and `id` in the same JSON object.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Frame<T> {
    pub v: u32,
    pub id: u64,
    #[serde(flatten)]
    pub body: T,
}

/// What sx asks a plugin.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The first message of every run. Says which versions and transports sx knows.
    Hello { sx_version: String, protocols: Vec<u32>, transports: Vec<String> },
    /// Asks for the hosts of the plugin.
    Hosts {},
}

/// What a plugin answers.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Hello(HelloReply),
    Hosts { hosts: Vec<HostItem> },
    Error { code: ErrorCode, message: String },
}

/// The answer to `hello`: who the plugin is and what it can do.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct HelloReply {
    /// The version of the message format that the plugin chose.
    pub protocol: u32,
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// What the plugin offers, for example `hosts`. The user approves a part of it.
    #[serde(default)]
    pub caps: Vec<String>,
    #[serde(default)]
    pub transports: Vec<String>,
}

/// A host that a plugin gives, or a change to a host that exists.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct HostItem {
    /// The name that ssh gets.
    pub alias: String,
    /// A name that stays the same when the alias changes. It is the alias when missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, String>,
    /// The host is left out of the list.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// The item changes the host with this alias, and does not add one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub patch: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    Unsupported,
    Internal,
    Denied,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "bad_request",
            ErrorCode::Unsupported => "unsupported",
            ErrorCode::Internal => "internal",
            ErrorCode::Denied => "denied",
        }
    }
}

/// The request frame, as one line without the newline.
pub fn encode(id: u64, body: &Request) -> String {
    serde_json::to_string(&Frame { v: PROTO_VERSION, id, body: body.clone() }).expect("a request is always JSON")
}

/// Reads one line from a plugin.
pub fn decode(line: &[u8]) -> Result<Frame<Reply>, String> {
    serde_json::from_slice::<Frame<Reply>>(line).map_err(|e| e.to_string())
}
