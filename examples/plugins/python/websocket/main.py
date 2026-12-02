"""An example plugin for sx that is a WebSocket server: it adds one host and one snippet.

sx connects to this server for each run and sends one JSON message in each text frame.
This folder is a uv project. Start the server with:  uv run main.py
Then add it with:  sx plugin add --url ws://127.0.0.1:8765
sx shows what it offers and asks you to allow it.
To ask for a token, start the server with PLUGIN_TOKEN set, and add the plugin with the same token (--token, or the Token field in the TUI).
The guide is docs/plugins.md in the sx repository.
"""
import asyncio
import json
import os
import sys
from http import HTTPStatus

from websockets.asyncio.server import serve

HOST = {"alias": "example1", "hostname": "192.0.2.10", "user": "admin", "tags": ["example"], "meta": {"note": "added by the example plugin"}}
SNIPPET = {"name": "example-hello", "content": "alias hello='echo hello from the example plugin'\n"}
TOKEN = os.environ.get("PLUGIN_TOKEN")
PORT = int(os.environ.get("PORT", "8765"))


def answer(msg):
    kind = msg.get("type")
    if kind == "hello":
        body = {"type": "hello", "protocol": 1, "name": "example.python-websocket", "version": "1.0.0",
                "caps": ["hosts", "snippets"], "transports": ["websocket"]}
    elif kind == "sync":
        # sx sends the list as it is. The plugin answers with the list it wants,
        # so it sends back every host it got, and adds its own. It answers with its
        # snippets in the same message. A real plugin reads its server here, and
        # skips its own cache when msg["fresh"] is true.
        hosts = [h for h in msg.get("hosts", []) if h.get("alias") != HOST["alias"]]
        body = {"type": "sync", "hosts": hosts + [HOST], "snippets": [SNIPPET]}
    else:
        body = {"type": "error", "code": "unsupported", "message": "unknown request"}
    return {"v": 1, "id": msg.get("id"), **body}


def check_token(connection, request):
    # sx sends the token in the request that opens the connection.
    if TOKEN is not None and request.headers.get("Authorization") != f"Bearer {TOKEN}":
        return connection.respond(HTTPStatus.UNAUTHORIZED, "a token is needed\n")
    return None


async def handle(connection):
    async for raw in connection:
        if isinstance(raw, bytes):
            continue
        try:
            msg = json.loads(raw)
        except ValueError:
            continue
        await connection.send(json.dumps(answer(msg)))


async def main():
    # The server listens on this machine only.
    async with serve(handle, "127.0.0.1", PORT, process_request=check_token):
        print(f"listening on ws://127.0.0.1:{PORT}", file=sys.stderr, flush=True)
        await asyncio.Future()


asyncio.run(main())
