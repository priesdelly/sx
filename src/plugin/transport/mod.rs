//! Runs a plugin as a child process and talks to it with one JSON line per message on stdin and stdout.
//!
//! A run is short and holds no state: start the command, say hello, send the requests one by one, and
//! close stdin. A plugin that offers `session.persistent`, and that the user approved to stay running,
//! is kept instead, and the next run uses the same process.

use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod websocket;

use super::proto::{self, CAP_PERSISTENT, ENCODINGS, Encoding, ErrorCode, HelloReply, MAX_LINE, MAX_STDERR, PROTO_VERSION, PROTOCOLS, Reply, Request, TRANSPORT_STDIO};

/// Why a run with a plugin failed.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginError {
    /// The command did not start.
    Spawn(String),
    /// The plugin at a URL cannot be reached.
    Connect(String),
    /// What the user approved is not what is saved now. The plugin is not used.
    Changed(String),
    /// The plugin did not answer in time. sx stopped it.
    Timeout,
    Io(String),
    /// The plugin wrote a line longer than [`MAX_LINE`].
    LineTooLong,
    /// The plugin closed stdout or stopped before it answered.
    Closed,
    /// The plugin wrote something that is not a valid reply.
    BadReply(String),
    /// The plugin speaks a version of the messages that sx does not know.
    NoCommonVersion(u32),
    /// The plugin answered the handshake with an error.
    Plugin { code: ErrorCode, message: String },
    /// The plugin answers with another name than the one that the user approved.
    Identity { expected: String, got: String },
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginError::Spawn(e) => write!(f, "cannot start the plugin: {e}"),
            PluginError::Connect(e) => write!(f, "cannot connect to the plugin: {e}"),
            PluginError::Changed(e) => write!(f, "{e}"),
            PluginError::Timeout => write!(f, "the plugin did not answer in time"),
            PluginError::Io(e) => write!(f, "cannot talk to the plugin: {e}"),
            PluginError::LineTooLong => write!(f, "the plugin wrote a line over {MAX_LINE} bytes"),
            PluginError::Closed => write!(f, "the plugin stopped before it answered"),
            PluginError::BadReply(e) => write!(f, "the plugin sent a reply that sx cannot read: {e}"),
            PluginError::NoCommonVersion(v) => write!(f, "the plugin speaks version {v} and sx speaks {PROTOCOLS:?}"),
            PluginError::Plugin { code, message } => write!(f, "the plugin refused: {} ({message})", code.as_str()),
            PluginError::Identity { expected, got } => write!(f, "the plugin answers as {got}, and you approved {expected}: run sx plugin enable again"),
        }
    }
}

/// What one run with a plugin gave back.
#[derive(Debug, Clone, PartialEq)]
pub struct Exchange {
    pub hello: HelloReply,
    /// One reply for each request, in the order of the requests.
    pub replies: Vec<Reply>,
}

/// A way to talk to a plugin.
pub trait Transport {
    /// Starts the plugin, says hello, sends each request and reads one reply for each. Everything
    /// has to finish within `timeout`.
    fn exchange(&mut self, requests: &[Request], timeout: Duration) -> Result<Exchange, PluginError>;

    /// What the plugin wrote on stderr in the last run. A transport with no stderr gives nothing.
    fn stderr(&self) -> &str {
        ""
    }
}

/// A plugin that is a command. `ssh box my-plugin` is a command too, so a plugin can run on another
/// machine.
pub struct StdioTransport {
    /// The name of the plugin, given to it as `SX_PLUGIN_NAME`.
    pub name: String,
    /// The program and its arguments. They are never given to a shell.
    pub argv: Vec<String>,
    /// The config directory, given to the plugin as `SX_HOME`.
    pub home: Option<PathBuf>,
    /// Names of environment variables that the plugin may see besides the short list.
    pub pass_env: Vec<String>,
    /// Variables that are set for the plugin.
    pub extra_env: Vec<(String, String)>,
    /// What the plugin wrote on stderr in the last run, up to [`MAX_STDERR`] bytes.
    pub stderr: String,
    /// The user approved `session.persistent`, so a plugin that offers it stays running.
    pub keep: bool,
    /// The name that the user approved. A plugin that answers with another name is refused.
    pub expect_name: Option<String>,
}

/// Variables the plugin gets from sx. A program needs `PATH`, and on Windows `SystemRoot`, to start.
const BASE_ENV: &[&str] = &["PATH", "HOME", "USERPROFILE", "SystemRoot", "TEMP", "TMP", "LANG", "LC_ALL"];

impl StdioTransport {
    pub fn new(name: &str, argv: Vec<String>) -> Self {
        StdioTransport { name: name.to_string(), argv, home: None, pass_env: Vec::new(), extra_env: Vec::new(), stderr: String::new(), keep: false, expect_name: None }
    }

    /// The whole environment of the plugin. The plugin never sees the rest of the environment of sx,
    /// for example `SSH_AUTH_SOCK`, unless the user lists it in `pass_env`.
    pub fn child_env(&self) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = BASE_ENV
            .iter()
            .map(|s| s.to_string())
            .chain(self.pass_env.iter().cloned())
            .filter_map(|k| std::env::var(&k).ok().map(|v| (k, v)))
            .collect();
        env.push(("SX_PLUGIN_NAME".into(), self.name.clone()));
        env.push(("SX_PROTOCOL".into(), PROTO_VERSION.to_string()));
        if let Some(home) = &self.home {
            env.push(("SX_HOME".into(), home.display().to_string()));
        }
        env.extend(self.extra_env.iter().cloned());
        env
    }
}

enum Ev {
    Line(Vec<u8>),
    TooLong,
    Eof,
    Fail(String),
}

/// Reads one line. A blank line is skipped.
fn read_line(reader: &mut BufReader<impl Read>) -> Ev {
    loop {
        let mut buf = Vec::new();
        match reader.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf) {
            Ok(0) => return Ev::Eof,
            Ok(_) => {
                if buf.len() > MAX_LINE && buf.last() != Some(&b'\n') {
                    return Ev::TooLong;
                }
                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                    buf.pop();
                }
                if !buf.is_empty() {
                    return Ev::Line(buf);
                }
            }
            Err(e) => return Ev::Fail(e.to_string()),
        }
    }
}

/// Reads one message that has its length (4 bytes, big endian) before it.
fn read_prefixed(reader: &mut BufReader<impl Read>) -> Ev {
    let mut length = [0u8; 4];
    match reader.read_exact(&mut length) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ev::Eof,
        Err(e) => return Ev::Fail(e.to_string()),
    }
    let length = u32::from_be_bytes(length) as usize;
    if length > MAX_LINE {
        return Ev::TooLong;
    }
    let mut body = vec![0u8; length];
    match reader.read_exact(&mut body) {
        Ok(()) => Ev::Line(body),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ev::Eof,
        Err(e) => Ev::Fail(e.to_string()),
    }
}

/// Sends the messages of `out` on the channel, one event for each.
///
/// The messages are lines until the plugin has answered hello. The reader then waits to learn the
/// encoding that the plugin chose, and goes on with lines or with messages that have a length.
fn read_frames(out: impl Read, tx: Sender<Ev>, encoding_rx: Receiver<Encoding>) {
    let mut reader = BufReader::new(out);
    let mut encoding = Encoding::Json;
    let mut hello_seen = false;
    loop {
        let event = match encoding {
            Encoding::Json => read_line(&mut reader),
            Encoding::Msgpack => read_prefixed(&mut reader),
        };
        let is_hello = !hello_seen && matches!(&event, Ev::Line(bytes) if bytes.first() == Some(&b'{'));
        let last = !matches!(event, Ev::Line(_));
        if tx.send(event).is_err() || last {
            return;
        }
        if is_hello {
            hello_seen = true;
            match encoding_rx.recv() {
                Ok(chosen) => encoding = chosen,
                Err(_) => return,
            }
        }
    }
}

/// Keeps the first [`MAX_STDERR`] bytes of `err` and reads the rest, so the plugin never blocks on a full pipe.
fn drain_stderr(mut err: impl Read, sink: Arc<Mutex<Vec<u8>>>, done: Sender<()>) {
    let mut chunk = [0u8; 4096];
    while let Ok(n) = err.read(&mut chunk) {
        if n == 0 {
            break;
        }
        let mut kept = sink.lock().unwrap_or_else(|e| e.into_inner());
        let room = MAX_STDERR.saturating_sub(kept.len());
        kept.extend_from_slice(&chunk[..n.min(room)]);
    }
    let _ = done.send(());
}

/// Writes one request and reads its reply before `deadline`.
///
/// With `skip_noise`, lines that do not start with `{` are skipped. That is for the first reply:
/// a command that is run through `ssh` or a login shell can print a banner before the plugin starts.
fn call(stdin: &mut ChildStdin, rx: &Receiver<Ev>, deadline: Instant, id: u64, request: &Request, encoding: Encoding, skip_noise: bool) -> Result<Reply, PluginError> {
    let mut out = proto::encode_bytes(encoding, id, request);
    match encoding {
        Encoding::Json => out.push(b'\n'),
        Encoding::Msgpack => {
            let length = u32::try_from(out.len()).map_err(|_| PluginError::Io("the request is too long".into()))?;
            out.splice(0..0, length.to_be_bytes());
        }
    }
    stdin.write_all(&out).and_then(|()| stdin.flush()).map_err(|e| PluginError::Io(e.to_string()))?;
    loop {
        let event = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        if skip_noise && matches!(&event, Ok(Ev::Line(bytes)) if bytes.first() != Some(&b'{')) {
            continue;
        }
        return match event {
        Ok(Ev::Line(bytes)) => read_reply(encoding, &bytes, id),
        Ok(Ev::TooLong) => Err(PluginError::LineTooLong),
        Ok(Ev::Eof) | Err(RecvTimeoutError::Disconnected) => Err(PluginError::Closed),
        Ok(Ev::Fail(e)) => Err(PluginError::Io(e)),
        Err(RecvTimeoutError::Timeout) => Err(PluginError::Timeout),
        };
    }
}

/// Reads one reply. Its version and its id must be right.
fn read_reply(encoding: Encoding, bytes: &[u8], id: u64) -> Result<Reply, PluginError> {
    let frame = proto::decode_bytes(encoding, bytes).map_err(PluginError::BadReply)?;
    if frame.v != PROTO_VERSION {
        return Err(PluginError::BadReply(format!("message version {}", frame.v)));
    }
    if frame.id != id {
        return Err(PluginError::BadReply(format!("the reply has id {}, the request has id {id}", frame.id)));
    }
    Ok(frame.body)
}

/// The first message of a run.
fn hello_request(transport: &str) -> Request {
    Request::Hello {
        sx_version: env!("CARGO_PKG_VERSION").to_string(),
        protocols: PROTOCOLS.to_vec(),
        transports: vec![transport.to_string()],
        encodings: ENCODINGS.iter().map(|e| e.to_string()).collect(),
    }
}

/// The encoding that the plugin chose for the messages after hello. Without a choice it is JSON.
fn chosen_encoding(hello: &HelloReply) -> Result<Encoding, PluginError> {
    match hello.encoding.as_deref() {
        None => Ok(Encoding::Json),
        Some(name) => Encoding::from_name(name).ok_or_else(|| PluginError::BadReply(format!("the plugin chose the encoding {name}, and sx offered {}", ENCODINGS.join(", ")))),
    }
}

/// Checks the answer to hello. `expect` is the name that the user approved: another name is an error.
fn accept_hello(reply: Reply, expect: Option<&str>) -> Result<HelloReply, PluginError> {
    let hello = match reply {
        Reply::Hello(h) => h,
        Reply::Error { code, message } => return Err(PluginError::Plugin { code, message }),
        _ => return Err(PluginError::BadReply("the first reply is not hello".into())),
    };
    if !PROTOCOLS.contains(&hello.protocol) {
        return Err(PluginError::NoCommonVersion(hello.protocol));
    }
    if let Some(want) = expect.filter(|w| *w != hello.name) {
        return Err(PluginError::Identity { expected: want.to_string(), got: hello.name });
    }
    Ok(hello)
}

/// A running plugin: the process and the pipes to it.
struct Session {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Ev>,
    /// The first bytes that the plugin wrote on stderr.
    kept: Arc<Mutex<Vec<u8>>>,
    /// Tells that the reader of stderr has ended.
    drained: Receiver<()>,
    hello: Option<HelloReply>,
    /// The encoding of the messages after hello.
    encoding: Encoding,
    /// Tells the reader of stdout which encoding the plugin chose.
    encoding_tx: Sender<Encoding>,
    /// The id of the next request.
    next_id: u64,
}

impl Session {
    fn start(argv: &[String], env: Vec<(String, String)>) -> Result<Session, PluginError> {
        let (program, args) = argv.split_first().ok_or_else(|| PluginError::Spawn("the command is empty".into()))?;
        let mut command = Command::new(program);
        command.args(args).env_clear().envs(env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|e| PluginError::Spawn(format!("{program}: {e}")))?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            let _ = child.kill();
            return Err(PluginError::Spawn("no pipes".into()));
        };
        let (tx, rx) = mpsc::channel();
        let (encoding_tx, encoding_rx) = mpsc::channel();
        std::thread::spawn(move || read_frames(stdout, tx, encoding_rx));
        let kept = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&kept);
        let (done, drained) = mpsc::channel();
        std::thread::spawn(move || drain_stderr(stderr, sink, done));
        Ok(Session { child, stdin, rx, kept, drained, hello: None, encoding: Encoding::Json, encoding_tx, next_id: 2 })
    }

    /// Says hello. `expect` is the name that the user approved: another name is an error.
    fn handshake(&mut self, deadline: Instant, expect: Option<&str>) -> Result<(), PluginError> {
        let reply = call(&mut self.stdin, &self.rx, deadline, 1, &hello_request(TRANSPORT_STDIO), Encoding::Json, true)?;
        let hello = accept_hello(reply, expect)?;
        self.encoding = chosen_encoding(&hello)?;
        let _ = self.encoding_tx.send(self.encoding);
        self.hello = Some(hello);
        Ok(())
    }

    /// Sends each request and reads one reply for each.
    fn ask(&mut self, deadline: Instant, requests: &[Request]) -> Result<Vec<Reply>, PluginError> {
        let mut replies = Vec::with_capacity(requests.len());
        for request in requests {
            let id = self.next_id;
            self.next_id += 1;
            replies.push(call(&mut self.stdin, &self.rx, deadline, id, request, self.encoding, false)?);
        }
        Ok(replies)
    }

    fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.kept.lock().unwrap_or_else(|e| e.into_inner())).to_string()
    }

    /// Ends the process and gives what it wrote on stderr. Closing stdin tells a plugin that is done
    /// reading that the run is over, and a plugin that did not fail gets a moment to stop on its own.
    fn finish(mut self, graceful: bool) -> String {
        drop(self.stdin);
        if graceful {
            let end = Instant::now() + Duration::from_millis(500);
            while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // A program that the plugin started can keep stderr open, so the wait has an end.
        let _ = self.drained.recv_timeout(Duration::from_millis(200));
        String::from_utf8_lossy(&self.kept.lock().unwrap_or_else(|e| e.into_inner())).to_string()
    }
}

/// The plugins that said they stay running, and that the user approved to do so. A plugin that is in
/// use is out of the list, so two runs for one plugin at the same time start two processes.
static POOL: Mutex<Vec<(String, Session)>> = Mutex::new(Vec::new());

fn pool() -> std::sync::MutexGuard<'static, Vec<(String, Session)>> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

fn pool_take(key: &str) -> Option<Session> {
    let mut pool = pool();
    let at = pool.iter().position(|(k, _)| k == key)?;
    Some(pool.remove(at).1)
}

fn pool_put(key: String, session: Session) {
    let mut pool = pool();
    if pool.iter().any(|(k, _)| *k == key) {
        drop(pool);
        session.finish(false);
    } else {
        pool.push((key, session));
    }
}

/// Ends the processes of the plugins that stay running. Each one gets its stdin closed, then a moment
/// to stop, then it is killed.
pub fn stop_all() {
    stop_where(|_| true);
}

/// Ends the process of one plugin, for example when the user turns it off.
pub fn stop(name: &str) {
    let prefix = format!("{name}\0");
    stop_where(|key| key.starts_with(&prefix));
}

fn stop_where(matches: impl Fn(&str) -> bool) {
    let mut gone = Vec::new();
    {
        let mut pool = pool();
        let mut i = 0;
        while i < pool.len() {
            if matches(&pool[i].0) {
                gone.push(pool.remove(i).1);
            } else {
                i += 1;
            }
        }
    }
    for session in gone {
        session.finish(true);
    }
}

impl StdioTransport {
    /// The key of the process of this plugin in the pool.
    fn key(&self) -> String {
        let env: Vec<String> = self.extra_env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!("{}\0{}\0{}\0{}", self.name, self.expect_name.as_deref().unwrap_or(""), self.argv.join("\0"), env.join("\0"))
    }
}

impl Transport for StdioTransport {
    fn stderr(&self) -> &str {
        &self.stderr
    }

    fn exchange(&mut self, requests: &[Request], timeout: Duration) -> Result<Exchange, PluginError> {
        self.stderr.clear();
        let deadline = Instant::now() + timeout;
        let key = self.key();
        if self.keep
            && let Some(mut session) = pool_take(&key)
        {
            match session.ask(deadline, requests) {
                Ok(replies) => {
                    self.stderr = session.stderr();
                    let hello = session.hello.clone().expect("a session in the pool has said hello");
                    pool_put(key, session);
                    return Ok(Exchange { hello, replies });
                }
                // The process ended between two runs, so a new one starts.
                Err(PluginError::Closed | PluginError::Io(_)) => {
                    session.finish(false);
                }
                Err(e) => {
                    self.stderr = session.finish(false);
                    return Err(e);
                }
            }
        }
        let mut session = Session::start(&self.argv, self.child_env())?;
        let result = session.handshake(deadline, self.expect_name.as_deref()).and_then(|()| session.ask(deadline, requests));
        match result {
            Ok(replies) => {
                let hello = session.hello.clone().expect("the handshake sets hello");
                if self.keep && hello.caps.iter().any(|c| c == CAP_PERSISTENT) {
                    self.stderr = session.stderr();
                    pool_put(key, session);
                } else {
                    self.stderr = session.finish(true);
                }
                Ok(Exchange { hello, replies })
            }
            Err(e) => {
                self.stderr = session.finish(false);
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests;
