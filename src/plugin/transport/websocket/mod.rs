//! Talks to a plugin that is a WebSocket server. sx connects to the URL, and each message is one text
//! frame with the same JSON as a line on stdio. sx starts nothing: the user or a service manager keeps
//! the server running.
//!
//! A run is short, as with a command: connect, say hello, send the requests one by one, and close.

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, Message, WebSocket};

use super::{Exchange, PluginError, Transport, accept_hello, chosen_encoding, hello_request, read_reply};
use crate::plugin::proto::{self, Encoding, MAX_LINE, Reply, Request, TRANSPORT_WEBSOCKET};

/// A plugin at a `ws://` or `wss://` address.
pub struct WebSocketTransport {
    /// The name of the plugin.
    pub name: String,
    pub url: String,
    /// The token, opened from `config.toml`. sx sends it as a bearer token in the request that opens
    /// the connection. A token that cannot be opened is an error.
    pub token: Option<Result<String, String>>,
    /// The name that the user approved. A plugin that answers with another name is refused.
    pub expect_name: Option<String>,
    /// The `url` is the one that the user approved.
    pub approved: bool,
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// The settings for `wss://`: the certificates of the system.
fn tls() -> Result<Arc<rustls::ClientConfig>, PluginError> {
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(cert);
            }
            if roots.is_empty() {
                return Err("the system has no root certificates to check the server".to_string());
            }
            // The ring provider has no post-quantum groups. The other choice, aws-lc-rs, needs a C toolchain to build.
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
        .map_err(PluginError::Connect)
}

fn map_error(e: tungstenite::Error) -> PluginError {
    use std::io::ErrorKind;
    match e {
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => PluginError::Closed,
        tungstenite::Error::Io(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => PluginError::Timeout,
        tungstenite::Error::Capacity(_) => PluginError::LineTooLong,
        e => PluginError::Io(e.to_string()),
    }
}

/// What is left of the time, or a timeout.
fn left(deadline: Instant) -> Result<Duration, PluginError> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() { Err(PluginError::Timeout) } else { Ok(left) }
}

/// Lets a read or a write on the socket wait until `deadline`.
fn limit(socket: &mut Socket, deadline: Instant) -> Result<(), PluginError> {
    let left = left(deadline)?;
    let tcp = match socket.get_mut() {
        MaybeTlsStream::Plain(s) => Some(&*s),
        MaybeTlsStream::Rustls(s) => Some(&s.sock),
        _ => None,
    };
    if let Some(tcp) = tcp {
        tcp.set_read_timeout(Some(left)).and_then(|()| tcp.set_write_timeout(Some(left))).map_err(|e| PluginError::Io(e.to_string()))?;
    }
    Ok(())
}

impl WebSocketTransport {
    fn connect(&self, deadline: Instant) -> Result<Socket, PluginError> {
        crate::plugin::spec::check_url(&self.url).map_err(PluginError::Connect)?;
        let mut request = self.url.as_str().into_client_request().map_err(|e| PluginError::Connect(e.to_string()))?;
        if let Some(token) = &self.token {
            let token = token.clone().map_err(PluginError::Connect)?;
            let mut value =
                HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| PluginError::Connect("the token is not valid in a header".into()))?;
            value.set_sensitive(true);
            request.headers_mut().insert("Authorization", value);
        }
        let secure = request.uri().scheme_str() == Some("wss");
        let host = request.uri().host().unwrap_or("").trim_start_matches('[').trim_end_matches(']').to_string();
        let port = request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
        let addrs = (host.as_str(), port).to_socket_addrs().map_err(|e| PluginError::Connect(format!("{host}: {e}")))?;
        let mut last = PluginError::Connect(format!("{host}: no address"));
        let mut stream = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, left(deadline)?) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last = PluginError::Connect(format!("{addr}: {e}")),
            }
        }
        let stream = stream.ok_or(last)?;
        let _ = stream.set_nodelay(true);
        let left = left(deadline)?;
        stream.set_read_timeout(Some(left)).and_then(|()| stream.set_write_timeout(Some(left))).map_err(|e| PluginError::Io(e.to_string()))?;
        let config = WebSocketConfig::default().max_message_size(Some(MAX_LINE)).max_frame_size(Some(MAX_LINE));
        let connector = if secure { Some(Connector::Rustls(tls()?)) } else { None };
        match tungstenite::client_tls_with_config(request, stream, Some(config), connector) {
            Ok((socket, _)) => Ok(socket),
            Err(tungstenite::HandshakeError::Failure(e)) => Err(match map_error(e) {
                PluginError::Io(e) => PluginError::Connect(e),
                other => other,
            }),
            Err(tungstenite::HandshakeError::Interrupted(_)) => Err(PluginError::Timeout),
        }
    }

    /// Sends a request: a text frame for JSON, and a binary frame for MessagePack.
    fn send(socket: &mut Socket, deadline: Instant, id: u64, request: &Request, encoding: Encoding) -> Result<(), PluginError> {
        limit(socket, deadline)?;
        let bytes = proto::encode_bytes(encoding, id, request);
        let message = match encoding {
            Encoding::Json => Message::text(String::from_utf8_lossy(&bytes).into_owned()),
            Encoding::Msgpack => Message::binary(bytes),
        };
        socket.send(message).map_err(map_error)
    }

    /// Reads the reply to the request with this id. The kind of frame must be the one of the encoding.
    fn receive(socket: &mut Socket, deadline: Instant, id: u64, encoding: Encoding) -> Result<Reply, PluginError> {
        loop {
            limit(socket, deadline)?;
            match (socket.read().map_err(map_error)?, encoding) {
                (Message::Text(text), Encoding::Json) => return read_reply(encoding, text.as_bytes(), id),
                (Message::Binary(bytes), Encoding::Msgpack) => return read_reply(encoding, &bytes, id),
                (Message::Binary(_), Encoding::Json) => return Err(PluginError::BadReply("a binary frame".into())),
                (Message::Text(_), Encoding::Msgpack) => return Err(PluginError::BadReply("a text frame".into())),
                (Message::Close(_), _) => return Err(PluginError::Closed),
                _ => {}
            }
        }
    }

    fn talk(&self, socket: &mut Socket, deadline: Instant, requests: &[Request]) -> Result<Exchange, PluginError> {
        Self::send(socket, deadline, 1, &hello_request(TRANSPORT_WEBSOCKET), Encoding::Json)?;
        let hello = accept_hello(Self::receive(socket, deadline, 1, Encoding::Json)?, self.expect_name.as_deref())?;
        let encoding = chosen_encoding(&hello)?;
        let mut replies = Vec::with_capacity(requests.len());
        for (i, request) in requests.iter().enumerate() {
            let id = i as u64 + 2;
            Self::send(socket, deadline, id, request, encoding)?;
            replies.push(Self::receive(socket, deadline, id, encoding)?);
        }
        Ok(Exchange { hello, replies })
    }
}

impl Transport for WebSocketTransport {
    fn exchange(&mut self, requests: &[Request], timeout: Duration) -> Result<Exchange, PluginError> {
        if !self.approved {
            return Err(PluginError::Changed(format!("the URL of {} is not the one that you approved: run sx plugin enable {} again", self.name, self.name)));
        }
        let deadline = Instant::now() + timeout;
        let mut socket = self.connect(deadline)?;
        let result = self.talk(&mut socket, deadline, requests);
        if limit(&mut socket, Instant::now() + Duration::from_millis(200)).is_ok() {
            let _ = socket.close(None);
        }
        result
    }
}

#[cfg(test)]
mod tests;
