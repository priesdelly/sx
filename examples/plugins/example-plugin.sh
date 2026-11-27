#!/usr/bin/env bash
# An example plugin for sx: it adds one snippet.
#
# sx starts this program and talks to it with one JSON message per line, on stdin and stdout.
# Add it with:  sx plugin add example -- bash /path/to/example-plugin.sh
# Then turn it on with:  sx plugin enable example
# The guide is docs/plugins.md in the sx repository.
#
# This plugin offers snippets only. To change the host list, a plugin must read the list that sx
# sends and send it back, and bash has no JSON parser. Use the Python or the Node example for hosts.

reply() { printf '{"v":1,"id":%s,%s}\n' "$1" "$2"; }

while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  type=$(printf '%s' "$line" | sed -n 's/.*"type":"\([a-z_.]*\)".*/\1/p')
  case "$type" in
    hello)
      reply "$id" '"type":"hello","protocol":1,"name":"example","version":"1.0.0","caps":["snippets"],"transports":["stdio"]' ;;
    snippets)
      reply "$id" '"type":"snippets","snippets":[{"name":"example-hello","content":"alias hello='"'"'echo hello from the example plugin'"'"'\n"}]' ;;
    *)
      reply "$id" '"type":"error","code":"unsupported","message":"unknown request"' ;;
  esac
done
