# Example sx plugin: Python, stdio

A small plugin for sx that adds one host (`example1`) and one snippet (`example-hello`).
sx starts the plugin as a command and talks to it over stdin and stdout.

You need [uv](https://docs.astral.sh/uv/). The plugin has no other dependency.

## Use it

1. Add the plugin. Use the full path of this folder:

   ```sh
   sx plugin add example -- uv run --directory /full/path/to/this/folder main.py
   ```

2. Turn it on. sx shows what the plugin offers and asks you to approve it:

   ```sh
   sx plugin enable example
   ```

3. Open `sx`. The host `example1` is in the host list, and the snippet is in the Snippets page.

To see what the plugin answers, run `sx plugin status example`.
To remove it, run `sx plugin remove example`.

`sx plugin init python` writes this folder and prints the exact command for step 1.
The guide is `docs/plugins.md` in the sx repository.
