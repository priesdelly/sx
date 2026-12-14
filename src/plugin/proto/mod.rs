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

/// A plugin that offers this stays running: sx keeps the process and sends the later requests to it.
pub const CAP_PERSISTENT: &str = "session.persistent";

/// The capabilities that this sx can use. A plugin may offer others, and sx ignores them.
pub const KNOWN_CAPS: &[&str] = &["hosts", "snippets", "profiles", "envs", "hook.before_connect", "hook.after_disconnect", CAP_PERSISTENT];

/// A plugin that is a command: sx writes on its stdin and reads its stdout.
pub const TRANSPORT_STDIO: &str = "stdio";

/// A plugin that is a WebSocket server at a URL.
pub const TRANSPORT_WEBSOCKET: &str = "websocket";

/// How a message is written. The first message of a run, `hello` and its answer, is always JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    /// One JSON text. On stdio it is one line, and in a WebSocket it is a text frame.
    #[default]
    Json,
    /// MessagePack, with the same names and values as the JSON. On stdio each message has a 4-byte
    /// length (big endian) before it, and in a WebSocket it is a binary frame.
    Msgpack,
}

/// The names of the encodings that sx offers in `hello`.
pub const ENCODINGS: &[&str] = &["json", "msgpack"];

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Json => "json",
            Encoding::Msgpack => "msgpack",
        }
    }

    pub fn from_name(name: &str) -> Option<Encoding> {
        match name {
            "json" => Some(Encoding::Json),
            "msgpack" => Some(Encoding::Msgpack),
            _ => None,
        }
    }
}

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
    Hello {
        sx_version: String,
        protocols: Vec<u32>,
        transports: Vec<String>,
        /// The encodings that sx knows. A plugin that does not name one uses `json`.
        #[serde(default)]
        encodings: Vec<String>,
    },
    /// Asks for everything the plugin gives. `hosts` is the host list as it is now, and the plugin
    /// answers with the list it wants. With `fresh`, the user asked for new data: the plugin
    /// should not answer from its cache.
    Sync {
        #[serde(default)]
        fresh: bool,
        hosts: Vec<HostItem>,
    },
    /// A connection is about to start. The plugin can refuse it or add ssh options.
    BeforeConnect {
        host: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hostname: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        /// The name of the environment of the host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<String>,
        /// Where the host came from: `config`, `known_hosts`, `history` or the name of a plugin.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// A connection ended. The plugin only answers that it got the message.
    AfterDisconnect { host: String, exit_code: i32, duration_ms: u64 },
}

/// What a plugin answers.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Hello(HelloReply),
    /// What the plugin gives. A part that is left out is not given: sx keeps the host list as it
    /// was, and takes no snippets, profiles or environments. `stop` ends the chain: the plugins
    /// after this one are not asked. Snippets, profiles and environments are read-only in sx.
    Sync {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hosts: Option<Vec<HostItem>>,
        #[serde(default)]
        stop: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snippets: Option<Vec<SnippetItem>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profiles: Option<Vec<ProfileItem>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        envs: Option<Vec<EnvItem>>,
    },
    /// The answer to `before_connect`. `block` refuses the connection and `reason` says why.
    /// `ssh_args` are options that sx checks, and then adds after the ones of the user.
    /// With `allow`, `profile`, `env` and `snippets` are enforced for this connection, as the same
    /// fields of a host are. The snippets must be snippets of the plugin itself.
    BeforeConnect {
        action: HookAction,
        #[serde(default)]
        reason: String,
        #[serde(default)]
        ssh_args: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        snippets: Vec<String>,
    },
    AfterDisconnect {},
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
    /// The encoding that the plugin chose from the list of sx, for the messages after `hello`.
    /// Without it the encoding is `json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
}

/// One snippet from a plugin. It is shell text, or vim, tmux, inputrc or prompt text: the name says
/// which, as for a snippet of the user.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SnippetItem {
    pub name: String,
    pub content: String,
}

/// One profile from a plugin: a prompt and the snippets that go together. The fields are those of a
/// profile of the user.
///
/// A name in `snippets` or `themes` with no `/` is a snippet of the plugin itself, and a `prompt` that
/// ends in `.prompt` is one too. A `prompt` of another kind is the name of a built-in theme.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ProfileItem {
    pub name: String,
    #[serde(default)]
    pub snippets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default)]
    pub themes: Vec<String>,
    #[serde(default = "yes")]
    pub title: bool,
    #[serde(default = "yes")]
    pub marks: bool,
}

fn yes() -> bool {
    true
}

/// One environment from a plugin. The fields are those of an environment of the user.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct EnvItem {
    pub name: String,
    /// The text of the badge and the title. Empty means the name in capitals.
    #[serde(default)]
    pub label: String,
    /// A color name, a number from 0 to 255, or `#rrggbb`.
    #[serde(default = "white")]
    pub color: String,
    /// Host name patterns that suggest this environment. `*` is any text and `?` is one character.
    #[serde(default)]
    pub patterns: Vec<String>,
    /// `badge` and `title` on the server, `confirm` before connecting, `guard` for the commands in
    /// `guard`. It is `badge` and `title` when left out.
    #[serde(default = "default_features")]
    pub features: Vec<String>,
    /// Command patterns that the `guard` feature asks about.
    #[serde(default)]
    pub guard: Vec<String>,
}

fn white() -> String {
    "white".to_string()
}

fn default_features() -> Vec<String> {
    vec!["badge".to_string(), "title".to_string()]
}

/// One host in the list that sx sends to a plugin and that the plugin sends back.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct HostItem {
    /// The name that ssh gets. It is what sx uses to tell the hosts apart.
    pub alias: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Seconds between keep-alive messages, passed to ssh as `ServerAliveInterval`. `0` turns it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, String>,
    /// The profile of the host. It is enforced: the choice of the user for the host does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The environment of the host. It is enforced like the profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// Snippets that the host always gets, after the ones of its profile. They are enforced: the user
    /// cannot take them off. Only the snippets of the plugin itself count, named `<plugin>/<name>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snippets: Vec<String>,
    /// Where the host came from: `config`, `known_hosts`, `history` or the name of a plugin. sx sets it in what
    /// it sends. sx ignores it in what comes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// What a `before_connect` hook decides.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HookAction {
    Allow,
    Block,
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

/// The request frame as bytes, without a newline and without a length.
pub fn encode_bytes(encoding: Encoding, id: u64, body: &Request) -> Vec<u8> {
    match encoding {
        Encoding::Json => encode(id, body).into_bytes(),
        Encoding::Msgpack => rmp_serde::to_vec_named(&Frame { v: PROTO_VERSION, id, body: body.clone() }).expect("a request is always MessagePack"),
    }
}

/// Reads one message from a plugin.
pub fn decode_bytes(encoding: Encoding, bytes: &[u8]) -> Result<Frame<Reply>, String> {
    match encoding {
        Encoding::Json => decode(bytes),
        Encoding::Msgpack => rmp_serde::from_slice::<Frame<Reply>>(bytes).map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests;
