# Example sx plugin: Node.js, stdio

A small plugin for sx that adds one host (`example1`) and one snippet (`example-hello`).
sx starts the plugin as a command and talks to it over stdin and stdout.

You need Node.js 22.18 or later and [pnpm](https://pnpm.io). Node runs the TypeScript file as it is, so there is no build step.
The plugin uses [`sx-plugin-sdk`](../../../../sdk/node). It is linked from this repository, so build it once first:

```sh
(cd ../../../../sdk/node && pnpm install && pnpm run build)
```

## Use it

1. Install the dependencies:

   ```sh
   pnpm install
   ```

2. Add the plugin. Use the full path of this folder. sx starts the plugin, shows what it offers and asks you to allow it:

   ```sh
   sx plugin add -- node /full/path/to/this/folder/src/index.ts
   ```

3. Open `sx`. The host `example1` is in the host list, and the snippet is in the Snippets page.

To see what the plugin answers, run `sx plugin status example.node-stdio`.
To remove it, run `sx plugin remove example.node-stdio`.
To check the types, run `pnpm run check`.

The guide is `docs/plugins.md` in the sx repository.
