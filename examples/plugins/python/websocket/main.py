"""An example plugin for sx that is a WebSocket server: it adds one host and one snippet.

sx connects to this server for each run and sends one JSON message in each text frame.
sx_plugin.py, next to this file, has the types and the code that runs the server.
This folder is a uv project. Start the server with:  uv run main.py
Then add it with:  sx plugin add --url ws://127.0.0.1:8765
sx shows what it offers and asks you to allow it.
To ask for a token, start the server with PLUGIN_TOKEN set, and add the plugin with the same token (--token, or the Token field in the TUI).
The guide is docs/plugins.md in the sx repository.
"""
import asyncio
import os

from sx_plugin import Host, Snippet, SyncRequest, SyncResult, define_plugin, serve_websocket

HOST: Host = {
    "alias": "example1",
    "hostname": "192.0.2.10",
    "user": "admin",
    "tags": ["example"],
    "meta": {"note": "added by the example plugin"},
}
SNIPPET: Snippet = {
    "name": "example-hello",
    "content": "alias hello='echo hello from the example plugin'\n",
}


def sync(request: SyncRequest) -> SyncResult:
    # sx sends the list as it is. The plugin answers with the list it wants,
    # so it sends back every host it got, and adds its own. It answers with its
    # snippets in the same message. A real plugin reads its server here, and
    # skips its own cache when request["fresh"] is true.
    hosts = [h for h in request["hosts"] if h["alias"] != HOST["alias"]]
    return {"hosts": hosts + [HOST], "snippets": [SNIPPET]}


plugin = define_plugin("example.python-websocket", "1.0.0", provides=("hosts", "snippets"), sync=sync)

# The server listens on this machine only.
asyncio.run(serve_websocket(plugin, port=int(os.environ.get("PORT", "8765")), token=os.environ.get("PLUGIN_TOKEN")))
