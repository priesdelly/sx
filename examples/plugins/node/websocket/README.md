# Example sx plugin: Node.js, WebSocket

A small plugin for sx that adds one host (`example1`) and one snippet (`example-hello`).
The plugin is a WebSocket server. You start it, and sx connects to its URL.

You need Node.js 22.18 or later. It runs the TypeScript file as it is.

## Use it

1. Install the dependency, then start the server and leave it running:

   ```sh
   npm install
   npm start
   ```

   It listens on `ws://127.0.0.1:8765`. The variable `PORT` changes the port.

2. In another terminal, add the plugin by its URL:

   ```sh
   sx plugin add example --url ws://127.0.0.1:8765
   ```

3. Turn it on. sx shows what the plugin offers and asks you to approve it:

   ```sh
   sx plugin enable example
   ```

4. Open `sx`. The host `example1` is in the host list, and the snippet is in the Snippets page.

## With a token

1. Start the server with a token:

   ```sh
   PLUGIN_TOKEN=secret npm start
   ```

2. Give sx the same token in a variable, and name that variable when you add the plugin:

   ```sh
   export EXAMPLE_TOKEN=secret
   sx plugin add example --url ws://127.0.0.1:8765 --token-env EXAMPLE_TOKEN
   ```

sx sends the token as `Authorization: Bearer <token>`. It never saves the token.
The variable must be set each time sx runs the plugin.

To check the types, run `npm run check`.

`sx plugin init node websocket` writes this folder.
The guide is `docs/plugins.md` in the sx repository.
