"""An example plugin for sx: it adds one host and one snippet.

sx starts this program and talks to it with one JSON message per line, on stdin and stdout.
This folder is a uv project. Add the plugin with:
    sx plugin add -- uv run --directory /path/to/example-plugin-python main.py
sx starts it, shows what it offers and asks you to allow it.
The guide is docs/plugins.md in the sx repository.
"""
import json
import sys

HOST = {"alias": "example1", "hostname": "192.0.2.10", "user": "admin", "tags": ["example"], "meta": {"note": "added by the example plugin"}}
SNIPPET = {"name": "example-hello", "content": "alias hello='echo hello from the example plugin'\n"}


def reply(msg_id, body):
    print(json.dumps({"v": 1, "id": msg_id, **body}), flush=True)


for line in sys.stdin:
    try:
        msg = json.loads(line)
    except ValueError:
        continue
    kind, msg_id = msg.get("type"), msg.get("id")
    if kind == "hello":
        reply(msg_id, {"type": "hello", "protocol": 1, "name": "example.python-stdio", "version": "1.0.0",
                       "caps": ["hosts", "snippets"], "transports": ["stdio"]})
    elif kind == "sync":
        # sx sends the list as it is. The plugin answers with the list it wants,
        # so it sends back every host it got, and adds its own. It answers with its
        # snippets in the same message. A real plugin reads its server here, and
        # skips its own cache when msg["fresh"] is true.
        hosts = [h for h in msg.get("hosts", []) if h.get("alias") != HOST["alias"]]
        reply(msg_id, {"type": "sync", "hosts": hosts + [HOST], "snippets": [SNIPPET]})
    else:
        reply(msg_id, {"type": "error", "code": "unsupported", "message": "unknown request"})
