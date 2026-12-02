# Example sx plugin: Python, stdio

A small plugin for sx that adds one host (`example1`) and one snippet (`example-hello`).
sx starts the plugin as a command and talks to it over stdin and stdout.
`main.py` has the logic of the plugin.
`sx_plugin.py` has the message types and the code that runs the plugin, so copy both files.

You need [uv](https://docs.astral.sh/uv/). The plugin has no other dependency.

## Use it

1. Add the plugin. Use the full path of this folder. sx starts the plugin, shows what it offers and asks you to allow it:

   ```sh
   sx plugin add -- uv run --directory /full/path/to/this/folder main.py
   ```

2. Open `sx`. The host `example1` is in the host list, and the snippet is in the Snippets page.

To see what the plugin answers, run `sx plugin status example.python-stdio`.
To remove it, run `sx plugin remove example.python-stdio`.

The guide is `docs/plugins.md` in the sx repository.
