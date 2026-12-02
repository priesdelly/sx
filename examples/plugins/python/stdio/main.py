"""An example plugin for sx: it adds one host and one snippet.

sx starts this program and talks to it with one JSON message per line, on stdin and stdout.
sx_plugin.py, next to this file, has the types and the code that runs the plugin.
This folder is a uv project. Add the plugin with:
    sx plugin add -- uv run --directory /path/to/example-plugin-python main.py
sx starts it, shows what it offers and asks you to allow it.
The guide is docs/plugins.md in the sx repository.
"""
from sx_plugin import Host, Snippet, SyncRequest, SyncResult, define_plugin, run_stdio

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


plugin = define_plugin("example.python-stdio", "1.0.0", provides=("hosts", "snippets"), sync=sync)

run_stdio(plugin)
