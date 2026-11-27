//! Runs a plugin as a child process and talks to it with one JSON line per message on stdin and stdout.
//!
//! A run is short and holds no state: start the command, say hello, send the requests one by one, and
//! close stdin. The same [`Transport`] trait can have another implementation later (a socket, HTTP).

use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::proto::{self, ErrorCode, HelloReply, MAX_LINE, MAX_STDERR, PROTO_VERSION, PROTOCOLS, Reply, Request, TRANSPORT_STDIO};

/// Why a run with a plugin failed.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginError {
    /// The command did not start.
    Spawn(String),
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
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginError::Spawn(e) => write!(f, "cannot start the plugin: {e}"),
            PluginError::Timeout => write!(f, "the plugin did not answer in time"),
            PluginError::Io(e) => write!(f, "cannot talk to the plugin: {e}"),
            PluginError::LineTooLong => write!(f, "the plugin wrote a line over {MAX_LINE} bytes"),
            PluginError::Closed => write!(f, "the plugin stopped before it answered"),
            PluginError::BadReply(e) => write!(f, "the plugin sent a reply that sx cannot read: {e}"),
            PluginError::NoCommonVersion(v) => write!(f, "the plugin speaks version {v} and sx speaks {PROTOCOLS:?}"),
            PluginError::Plugin { code, message } => write!(f, "the plugin refused: {} ({message})", code.as_str()),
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
}

/// Variables the plugin gets from sx. A program needs `PATH`, and on Windows `SystemRoot`, to start.
const BASE_ENV: &[&str] = &["PATH", "HOME", "USERPROFILE", "SystemRoot", "TEMP", "TMP", "LANG", "LC_ALL"];

impl StdioTransport {
    pub fn new(name: &str, argv: Vec<String>) -> Self {
        StdioTransport { name: name.to_string(), argv, home: None, pass_env: Vec::new(), extra_env: Vec::new(), stderr: String::new() }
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

/// Sends the lines of `out` on the channel, one event for each. A blank line is skipped.
fn read_lines(out: impl Read, tx: Sender<Ev>) {
    let mut reader = BufReader::new(out);
    loop {
        let mut buf = Vec::new();
        match reader.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf) {
            Ok(0) => {
                let _ = tx.send(Ev::Eof);
                return;
            }
            Ok(_) => {
                if buf.len() > MAX_LINE && buf.last() != Some(&b'\n') {
                    let _ = tx.send(Ev::TooLong);
                    return;
                }
                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                    buf.pop();
                }
                if !buf.is_empty() && tx.send(Ev::Line(buf)).is_err() {
                    return;
                }
            }
            Err(e) => {
                let _ = tx.send(Ev::Fail(e.to_string()));
                return;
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
fn call(stdin: &mut ChildStdin, rx: &Receiver<Ev>, deadline: Instant, id: u64, request: &Request, skip_noise: bool) -> Result<Reply, PluginError> {
    let mut line = proto::encode(id, request);
    line.push('\n');
    stdin.write_all(line.as_bytes()).and_then(|()| stdin.flush()).map_err(|e| PluginError::Io(e.to_string()))?;
    loop {
        let event = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        if skip_noise && matches!(&event, Ok(Ev::Line(bytes)) if bytes.first() != Some(&b'{')) {
            continue;
        }
        return match event {
        Ok(Ev::Line(bytes)) => {
            let frame = proto::decode(&bytes).map_err(PluginError::BadReply)?;
            if frame.v != PROTO_VERSION {
                return Err(PluginError::BadReply(format!("message version {}", frame.v)));
            }
            if frame.id != id {
                return Err(PluginError::BadReply(format!("the reply has id {}, the request has id {id}", frame.id)));
            }
            Ok(frame.body)
        }
        Ok(Ev::TooLong) => Err(PluginError::LineTooLong),
        Ok(Ev::Eof) | Err(RecvTimeoutError::Disconnected) => Err(PluginError::Closed),
        Ok(Ev::Fail(e)) => Err(PluginError::Io(e)),
        Err(RecvTimeoutError::Timeout) => Err(PluginError::Timeout),
        };
    }
}

/// The handshake and then the requests.
fn talk(stdin: &mut ChildStdin, rx: &Receiver<Ev>, deadline: Instant, requests: &[Request]) -> Result<Exchange, PluginError> {
    let hello = Request::Hello {
        sx_version: env!("CARGO_PKG_VERSION").to_string(),
        protocols: PROTOCOLS.to_vec(),
        transports: vec![TRANSPORT_STDIO.to_string()],
    };
    let hello = match call(stdin, rx, deadline, 1, &hello, true)? {
        Reply::Hello(h) => h,
        Reply::Error { code, message } => return Err(PluginError::Plugin { code, message }),
        _ => return Err(PluginError::BadReply("the first reply is not hello".into())),
    };
    if !PROTOCOLS.contains(&hello.protocol) {
        return Err(PluginError::NoCommonVersion(hello.protocol));
    }
    let mut replies = Vec::with_capacity(requests.len());
    for (i, request) in requests.iter().enumerate() {
        replies.push(call(stdin, rx, deadline, i as u64 + 2, request, false)?);
    }
    Ok(Exchange { hello, replies })
}

impl Transport for StdioTransport {
    fn stderr(&self) -> &str {
        &self.stderr
    }

    fn exchange(&mut self, requests: &[Request], timeout: Duration) -> Result<Exchange, PluginError> {
        self.stderr.clear();
        let deadline = Instant::now() + timeout;
        let (program, args) = self.argv.split_first().ok_or_else(|| PluginError::Spawn("the command is empty".into()))?;
        let mut command = Command::new(program);
        command.args(args).env_clear().envs(self.child_env()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|e| PluginError::Spawn(format!("{program}: {e}")))?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            let _ = child.kill();
            return Err(PluginError::Spawn("no pipes".into()));
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || read_lines(stdout, tx));
        let kept = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&kept);
        let (done, finished) = mpsc::channel();
        std::thread::spawn(move || drain_stderr(stderr, sink, done));

        let result = talk(&mut stdin, &rx, deadline, requests);
        // Closing stdin tells a plugin that is done reading that the run is over.
        drop(stdin);
        if result.is_ok() {
            let end = Instant::now() + Duration::from_millis(500);
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        // A program that the plugin started can keep stderr open, so the wait has an end.
        let _ = finished.recv_timeout(Duration::from_millis(200));
        self.stderr = String::from_utf8_lossy(&kept.lock().unwrap_or_else(|e| e.into_inner())).to_string();
        result
    }
}

#[cfg(test)]
mod tests;
