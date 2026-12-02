# Example sx plugin: Node.js, WebSocket

A small plugin for sx that adds one host (`example1`) and one snippet (`example-hello`).
The plugin is a WebSocket server. You start it, and sx connects to its URL.

You need Node.js 22.18 or later and [pnpm](https://pnpm.io). Node runs the TypeScript file as it is.
The plugin uses [`sx-plugin-sdk`](../../../../sdk/node). It is linked from this repository, so build it once first:

```sh
(cd ../../../../sdk/node && pnpm install && pnpm run build)
```

## Use it

1. Install the dependency, then start the server and leave it running:

   ```sh
   pnpm install
   pnpm start
   ```

   It listens on `ws://127.0.0.1:8765`. The variable `PORT` changes the port.

2. In another terminal, add the plugin by its URL. sx shows what the plugin offers and asks you to allow it:

   ```sh
   sx plugin add --url ws://127.0.0.1:8765
   ```

3. Open `sx`. The host `example1` is in the host list, and the snippet is in the Snippets page.

## With a token

1. Start the server with a token:

   ```sh
   PLUGIN_TOKEN=secret pnpm start
   ```

2. Add the plugin with the same token. In the TUI, type it in the Token field:

   ```sh
   sx plugin add --url ws://127.0.0.1:8765 --token secret
   ```

sx sends the token as `Authorization: Bearer <token>`.
sx saves the token in `config.toml`, sealed with a key that it makes.

To check the types, run `pnpm run check`.

The guide is `docs/plugins.md` in the sx repository.
