"""A small library for sx plugins: the message types, and the code that runs a plugin as a WebSocket server.

It is part of this example, so copy it with main.py. It needs the package websockets.
The protocol is in docs/plugins.md in the sx repository.
"""
import asyncio
import json
import re
import sys
from dataclasses import dataclass, field
from http import HTTPStatus
from typing import Any, Callable, Literal, Optional, TypedDict

PROTOCOL = 1


class _HostBase(TypedDict):
    # The name that ssh gets. sx tells hosts apart by it.
    alias: str


class Host(_HostBase, total=False):
    """One host. sx sends the list it has, and the plugin answers with the list it wants."""

    hostname: str
    user: str
    port: int
    tags: list[str]
    meta: dict[str, str]
    # Leave profile and env out unless you must set them: sx enforces them.
    profile: str
    env: str
    # Snippets of this plugin (<plugin>/<name>) that the host must get. The user cannot take them off.
    snippets: list[str]
    # Seconds between keep-alive messages, passed to ssh as ServerAliveInterval. 0 turns it off.
    # The keep-alive that the user saved for the host wins.
    keepalive: int
    # Where the host came from. sx sets it in what it sends, and ignores it in what comes back.
    source: str


class Snippet(TypedDict):
    name: str
    content: str


class SyncRequest(TypedDict):
    type: Literal["sync"]
    id: int
    # The user asked for new data: do not answer from your own cache.
    fresh: bool
    hosts: list[Host]


class _BeforeConnectBase(TypedDict):
    type: Literal["before_connect"]
    id: int
    host: str


class BeforeConnectRequest(_BeforeConnectBase, total=False):
    hostname: str
    user: str
    port: int
    env: str
    source: str


class AfterDisconnectRequest(TypedDict):
    type: Literal["after_disconnect"]
    id: int
    host: str
    exit_code: int
    duration_ms: int


class SyncResult(TypedDict, total=False):
    """What a sync handler returns. A part that is left out is not given."""

    hosts: list[Host]
    # End the chain: the plugins after this one are not asked for hosts.
    stop: bool
    snippets: list[Snippet]
    profiles: list[dict[str, Any]]
    envs: list[dict[str, Any]]


class HookDecision(TypedDict, total=False):
    """What a before_connect handler decides. Return nothing to allow the connection."""

    action: Literal["allow", "block"]
    # Why the connection is refused. Shown to the user.
    reason: str
    # Options for ssh. sx checks them, and refuses the list when one is not allowed.
    ssh_args: list[str]
    # Leave profile and env out unless you must set them: sx enforces them for this connection.
    profile: str
    env: str
    # Snippets of this plugin (<plugin>/<name>) that this connection must get.
    snippets: list[str]


class PluginError(Exception):
    """Raise it from a handler to answer with an error that has this code."""

    def __init__(self, message: str, code: str = "internal"):
        super().__init__(message)
        self.code = code


@dataclass
class Plugin:
    name: str
    version: str
    caps: list[str] = field(default_factory=list)
    sync: Optional[Callable[[SyncRequest], Optional[SyncResult]]] = None
    before_connect: Optional[Callable[[BeforeConnectRequest], Optional[HookDecision]]] = None
    after_disconnect: Optional[Callable[[AfterDisconnectRequest], None]] = None


_NAME = re.compile(r"^[a-z0-9-]+\.[a-z0-9-]+$")


def define_plugin(
    name: str,
    version: str,
    provides: tuple[str, ...] = (),
    sync=None,
    before_connect=None,
    after_disconnect=None,
    persistent: bool = False,
) -> Plugin:
    """Checks the arguments and works out the capabilities.

    `provides` says what the sync handler gives: hosts, snippets, profiles or envs.
    The user approves each one, so list only what you use.
    """
    if not _NAME.match(name):
        raise ValueError(f"the plugin name {name!r} must have the form namespace.name, with a-z, 0-9 and - only")
    if sync and not provides:
        raise ValueError('a plugin with a sync handler must say what it provides, for example provides=("hosts",)')
    caps = list(provides) if sync else []
    if before_connect:
        caps.append("hook.before_connect")
    if after_disconnect:
        caps.append("hook.after_disconnect")
    if persistent:
        caps.append("session.persistent")
    return Plugin(name, version, caps, sync, before_connect, after_disconnect)


def _error(code: str, message: str) -> dict:
    return {"type": "error", "code": code, "message": message}


def dispatch(plugin: Plugin, request: dict, transport: str = "websocket") -> dict:
    """Answers one request, without the header. A handler that raises gives an error reply, so the plugin keeps running."""
    try:
        kind = request.get("type")
        if kind == "hello":
            if PROTOCOL not in request.get("protocols", []):
                return _error("unsupported", f"sx offers protocols {request.get('protocols')}, this plugin speaks {PROTOCOL}")
            return {
                "type": "hello",
                "protocol": PROTOCOL,
                "name": plugin.name,
                "version": plugin.version,
                "caps": plugin.caps,
                "transports": [transport],
            }
        if kind == "sync":
            if not plugin.sync:
                return _error("unsupported", "this plugin does not answer sync")
            return {"type": "sync", **(plugin.sync(request) or {})}
        if kind == "before_connect":
            if not plugin.before_connect:
                return _error("unsupported", "this plugin has no before_connect hook")
            # A hook that returns nothing allows the connection.
            return {"type": "before_connect", "action": "allow", **(plugin.before_connect(request) or {})}
        if kind == "after_disconnect":
            if not plugin.after_disconnect:
                return _error("unsupported", "this plugin has no after_disconnect hook")
            plugin.after_disconnect(request)
            return {"type": "after_disconnect"}
        # A request type that a later sx adds. The guide says to refuse what you do not know.
        return _error("unsupported", f"unknown request {kind!r}")
    except PluginError as e:
        return _error(e.code, str(e))
    except Exception as e:  # noqa: BLE001 - the plugin must keep running
        return _error("internal", str(e))


async def serve_websocket(plugin: Plugin, port: int = 8765, host: str = "127.0.0.1", token: Optional[str] = None) -> None:
    """Runs the plugin as a server. sx sends one JSON message in each text frame.

    With a token, the server refuses a connection that does not send it as a bearer token.
    """
    from websockets.asyncio.server import serve

    def check_token(connection, request):
        # sx sends the token in the request that opens the connection.
        if token is not None and request.headers.get("Authorization") != f"Bearer {token}":
            return connection.respond(HTTPStatus.UNAUTHORIZED, "a token is needed\n")
        return None

    async def handle(connection):
        async for raw in connection:
            if isinstance(raw, bytes):
                continue
            try:
                request = json.loads(raw)
            except ValueError:
                continue
            reply = {"v": PROTOCOL, "id": request.get("id"), **dispatch(plugin, request)}
            await connection.send(json.dumps(reply))

    async with serve(handle, host, port, process_request=check_token):
        print(f"listening on ws://{host}:{port}", file=sys.stderr, flush=True)
        await asyncio.Future()
