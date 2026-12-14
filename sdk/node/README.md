# sx-plugin-sdk

Write a plugin for [sx](https://github.com/vittee/sx) in Node.js or TypeScript.
The package has the types of every message of the plugin protocol, and the code that runs a plugin over stdio or a WebSocket.
You write only the logic.
The guide for plugin authors is `docs/plugins.md` in the sx repository.

## MessagePack

The messages are JSON, and that needs nothing more.
To send them as MessagePack, set `encoding: "msgpack"` and install one more package.
The SDK has no MessagePack code of its own.
Both packages below are optional peer dependencies, so a plugin that uses JSON installs neither.

- `@msgpack/msgpack`
  - Pros: it is written in TypeScript, it has builds for ES modules and for CommonJS, and it supports MessagePack extensions and timestamps.
  - Cons: it is bigger, about 900 KB on disk with both builds and the sources.
- `notepack.io`
  - Pros: it is small, about 90 KB on disk, and it describes itself as fast.
    This README did not measure that.
  - Cons: it has a CommonJS build only. `import` still works, but a bundler or Node loads it as CommonJS.

Both have no dependencies, include their types, and work the same with the SDK.
The messages of sx need only maps, lists, text, numbers and booleans, so the extra features of `@msgpack/msgpack` are not needed.
Pick one by size and by what your project already uses.

```sh
pnpm add @msgpack/msgpack
pnpm add notepack.io
```

The SDK uses `@msgpack/msgpack` first, and `notepack.io` when it is not installed.
To choose one yourself, pass the module:

```ts
import * as msgpack from "@msgpack/msgpack";

await runStdio(plugin, { msgpack });
```

`msgpackCodec` wraps either package, so the plugin code is the same, and it leaves out the fields that are `undefined`, as JSON does.
If sx does not offer `msgpack`, the messages stay JSON.

## A plugin

```ts
import { definePlugin, runStdio } from "sx-plugin-sdk";

const plugin = definePlugin({
  name: "acme.inventory",
  version: "1.0.0",
  provides: ["hosts", "snippets"],
  async sync({ hosts, fresh }) {
    // sx sends its host list. Answer with the list you want.
    // With `fresh`, the user asked for new data: skip your own cache.
    return {
      hosts: [
        ...hosts,
        {
          alias: "cloud1",
          hostname: "10.1.2.3",
          tags: ["cloud"],
          keepalive: 30,
        },
      ],
      snippets: [
        {
          name: "cloud-hello",
          content: "alias hello='echo hello'\n",
        },
      ],
    };
  },
  beforeConnect({ host }) {
    if (host === "frozen") {
      return {
        action: "block",
        reason: "this host is frozen",
      };
    }
  },
});

await runStdio(plugin);
```

Add it to sx with `sx plugin add -- node /path/to/plugin.ts`.
Node 22.18 or later runs a TypeScript file as it is.

## What you write

`definePlugin` takes these options:

| Option | What it does |
|---|---|
| `name` | The name, `namespace.name`. |
| `version` | Shown to the user when they approve the plugin. |
| `provides` | What `sync` gives: `hosts`, `snippets`, `profiles` or `envs`. The user approves each one. |
| `sync` | Gets the host list and `fresh`. Returns the parts that the plugin gives. |
| `beforeConnect` | Runs before ssh starts. Returns `block` to refuse, or `ssh_args` to add options. It can also set `profile`, `env` and its own `snippets` for the connection. |
| `afterDisconnect` | Runs when a connection ends. |
| `persistent` | Keeps the process running between requests. |
| `encoding` | `json` (the default) or `msgpack`. |

- A part that `sync` leaves out is not given. sx keeps its host list as it was.
- A handler that throws gives an `error` reply, and the plugin keeps running. Throw a `PluginError` to choose the `code`.
- The field names are the ones on the wire, such as `ssh_args` and `exit_code`.
- `console.log` writes to stderr while `runStdio` runs, because stdout belongs to the protocol.

## A WebSocket server

```ts
import { serveWebSocket } from "sx-plugin-sdk";

await serveWebSocket(plugin, { port: 8765, token: process.env["PLUGIN_TOKEN"] });
```

This needs the package `ws` (`pnpm add ws`).
The server listens on this machine only, unless you pass `host`.
Add it with `sx plugin add --url ws://127.0.0.1:8765`.

## Test a plugin

`dispatch` answers one request without a process:

```ts
import { dispatch } from "sx-plugin-sdk";

const reply = await dispatch(plugin, { v: 1, id: 2, type: "sync", fresh: false, hosts: [] });
```

## Develop the package

```sh
pnpm install
pnpm run check
pnpm test
pnpm run build
```

The tests run a plugin as a process, over stdio and over a WebSocket, in JSON and in MessagePack with both packages.
