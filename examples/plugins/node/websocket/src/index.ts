// An example plugin for sx that is a WebSocket server: it adds one host and one snippet.
//
// sx connects to this server for each run and sends one JSON message in each text frame.
// The package sx-plugin-sdk has the types and the code that serves and answers the messages.
// Start it with:  pnpm install, then  pnpm start
// Then add it with:  sx plugin add --url ws://127.0.0.1:8765
// sx shows what it offers and asks you to allow it.
// To ask for a token, start the server with PLUGIN_TOKEN set, and add the plugin with the same token (--token, or the Token field in the TUI).
// Node 22.18 or later runs the TypeScript file as it is. `pnpm run check` type-checks it.
// The guide is docs/plugins.md in the sx repository.
import { definePlugin, serveWebSocket } from "sx-plugin-sdk";
import type { Host } from "sx-plugin-sdk";

const HOST: Host = {
  alias: "example1",
  hostname: "192.0.2.10",
  user: "admin",
  tags: ["example"],
  meta: { note: "added by the example plugin" },
};

const SNIPPET = {
  name: "example-hello",
  content: "alias hello='echo hello from the example plugin'\n",
};

const TOKEN = process.env["PLUGIN_TOKEN"];
const PORT = Number(process.env["PORT"] ?? "8765");

const plugin = definePlugin({
  name: "example.node-websocket",
  version: "1.0.0",
  provides: ["hosts", "snippets"],

  // sx sends the list as it is. The plugin answers with the list it wants,
  // so it sends back every host it got, and adds its own. It answers with its
  // snippets in the same message. A real plugin reads its server here, and
  // skips its own cache when fresh is true.
  sync({ hosts }) {
    return {
      hosts: [...hosts.filter((h) => h.alias !== HOST.alias), HOST],
      snippets: [SNIPPET],
    };
  },
});

// The server listens on this machine only. sx sends the token in the request that opens the connection.
await serveWebSocket(plugin, { port: PORT, ...(TOKEN === undefined ? {} : { token: TOKEN }) });
console.error(`listening on ws://127.0.0.1:${PORT}`);
