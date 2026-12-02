// An example plugin for sx: it adds one host and one snippet.
//
// sx starts this program and talks to it with one JSON message per line, on stdin and stdout.
// The package sx-plugin-sdk has the types and the code that reads and answers the messages.
// Install it with `pnpm install`, then add the plugin with:  sx plugin add -- node /path/to/example-plugin-node/src/index.ts
// sx starts it, shows what it offers and asks you to allow it.
// Node 22.18 or later runs the TypeScript file as it is. `pnpm run check` type-checks it.
// The guide is docs/plugins.md in the sx repository.
import { definePlugin, runStdio } from "sx-plugin-sdk";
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

const plugin = definePlugin({
  name: "example.node-stdio",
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

await runStdio(plugin);
