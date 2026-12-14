# Changelog

## v0.7.0 - 2026-12-12

### Features

- Dim the host keys that need a selection
- Add a keep-alive option per host and a global default
- Let a plugin set the keep-alive of a host
- Add a Settings page for the global options
- Delete a host from the history with Ctrl-D
- Show the Settings tab as a gear
- Ask to reconnect when a session breaks
- Draw the Settings page like the Envs form
- Run a command on many hosts with sx --on
- Add keepalive to the plugin SDK and the Python example

### Fixes

- Do not select a host that only partly matches the search
- Read the Windows ssh exit -1 as 255
- Keep the saved options before a remote command
- Stop a broadcast on a broken config and on a closed pipe
- Check each command of a broadcast against the guard

### Refactoring

- Write the history atomically and tidy the broadcast and Settings code

### Documentation

- Re-record the demo gif for 0.6.0
- Describe the Settings keys and the reconnect code
- Record the screenshots and the gif for 0.7.0
- State the config and atomic write rules


## v0.6.0 - 2026-12-08

### Features

- Clear only the host first when Esc is pressed in a user@host search
- List the prompt themes in A-Z order
- Add the plugin protocol and the stdio transport
- Add the plugin config and the approval hash
- Add the sx plugin commands
- Show hosts from plugins
- Let plugins change the host list one after the other
- Show read-only snippets from plugins
- Show read-only profiles from plugins
- Show read-only environments from plugins
- Keep the tags and meta of the hosts from plugins
- Search the tags and meta of a host
- Show the tags and meta of the selected host
- Add the connection hook messages to the plugin protocol
- Decide a connection from the hooks of the plugins
- Run the plugin hooks when sx connects
- Add the Plugins tab
- List the profiles and environments of a plugin on the Plugins tab
- List the profiles and environments of plugins read-only on their pages
- Add example plugins in bash, python and node
- Add sx plugin init to write an example plugin
- Make the example plugins a uv and a TypeScript project
- Keep a plugin running between runs and check the name it approved
- Add plugins at a WebSocket URL
- Let a plugin choose MessagePack for its messages
- Add WebSocket example plugins for Python and Node
- Mark the hosts, snippets, profiles and envs that a plugin gave
- Remove the sx plugin init command
- Add a plugin in one step and sync it with one message
- Add the sx-plugin-sdk package for Node plugins
- Use the SDK in the Node examples and update the example READMEs
- Publish the SDK to npm from an sdk-v tag
- Add a small plugin library to the Python examples
- Let a plugin set the profile and the environment of a host
- Underline the tab under the mouse
- Let a before_connect hook set the profile and the environment
- Let a plugin force its own snippets for a host or a connection
- Let named connection options choose a profile
- Add catppuccin prompt themes

### Fixes

- Mark the whole search text in a host, not its first letters
- Name the entry point in the Node examples
- Do not bring back a host that a plugin removed
- Write the arrows in the key hints as symbols
- Do not run the release workflow on sdk tags
- Remove the extra space before user@host in the cinnamon and larserikfinholt themes
- Do not put a space before the env badge at the start of a line
- Turn extdebug on only while the guard skips a command
- Remove the extra space before user@host in the aliens theme
- Use an at sign in the kali theme so the lines stay aligned
- Show what Esc does in the Hosts footer while a search is typed
- Put hosts that match the search text exactly before loose matches
- Keep the tag and meta search in the ranked host search
- Sort favorites then by name in the default host order
- Hide the fields in the options form while a name is typed
- Make the hints of the options form plain text
- Keep the wheel from moving between the fields of the options form
- Size the prompt list to its longest theme name
- Select web1 in the screenshot tape
- Let the changelog config match only v tags, not sdk-v tags

### Refactoring

- Keep the approved plugin content in one module
- Move the plugin tests next to the modules they test
- Make the plugin modules with tests directories
- Move the protocol and transport tests into their modules
- Group the example plugins by language and transport

### Documentation

- Check the plugin guide against the protocol and add advice for authors
- Show the JSON of the plugin guide on many lines
- Add a README to each example plugin
- Explain the MessagePack choices before the code in the SDK README
- Re-record the screenshots
- Show the Plugins page screenshot in the README
- Rewrite the Plugins page text in the README


## v0.5.0 - 2026-11-27

### Features

- Let a profile turn the terminal window title and prompt marks off
- Add front matter to snippets and show its description on Profiles
- Give the presets front matter with a version and replace older ones on init --presets
- Leave out snippets of the profile for one host in the Extras popup and let it be dragged
- Edit the Hosts search box with the shared editor and mark the matches in the list
- Tag hosts with an environment that shows a colored badge and title and can ask before connecting
- Ask before running guarded commands on a host of an environment
- Show the server, guarded commands and payload size in sx-info, in a new order and in color
- Add sx-zsh, which starts zsh with your prompt translated from bash
- Color the question that the guard asks
- Port the oh-my-posh themes and say in the preview when a theme needs a Nerd Font or truecolor
- Choose per profile the themes that sx-theme offers on the server
- Let a prompt snippet say in its front matter that it needs a Nerd Font
- Select text in the snippet editor, the host search and the environment rows
- Edit the connection options with the shared editor and switch options with Ctrl-Left and Ctrl-Right
- Undo and redo in every text box with Ctrl-Z and Ctrl-Y
- Ask what to do with unsaved changes when leaving the snippet editor
- Make the questions modal and blink them on a click
- Hide a status message after a few seconds
- Show the number of jobs in the prompt (#1)

### Fixes

- Show (y/N) in the delete prompt
- Show the payload size in its own box on the Profiles page
- Ignore the wheel over an unfocused Prompt pane and open a prompt snippet on double click
- Block Ctrl-C at the unsaved-changes question

### Refactoring

- Raise the payload size warning to 28 KB

### Documentation

- Re-record the demo, add the Envs page and show the badge in the screenshots
- Describe environments in the feature list, the Envs page and the layout
- Note the server bash, the no-write rule and the demo tape in AGENT.md
- Add the licenses of the code that the themes come from
- Rewrite the introduction, install, usage and how it works
- Rewrite the TUI section
- Rewrite the configuration and snippet kinds sections
- Add the front matter section and rewrite the prompt themes and snippet presets
- Rewrite the commands on the server
- Rewrite the environments section
- Rewrite the terminal integration, limitations, build and license sections
- Describe how to write the guard rules
- Note the shared editor, the modal questions and the status timeout in AGENT.md
- Note the README style in AGENT.md
- Say that Ctrl-Left and Ctrl-Right switch the named options in the options form
- Say that Esc in the snippet editor asks about unsaved changes
- Re-record the demo and the screenshots


## v0.4.0 - 2026-11-23

### Features

- Add the colorterm preset
- Add the no-history preset
- Add clip to copy to the local clipboard
- Set the terminal title on the server and restore it after
- Mark prompts for the terminal with OSC 133
- Add sx-theme to switch prompts in a session
- Add sx-sudo to keep your shell under sudo
- Add sx-tmux to give tmux windows your shell
- Add man-colors, cmd-colors and utf8 shell presets
- Add dir-keys preset to walk back and forward through directories
- Add history-search, keys-fix and sudo-esc inputrc presets
- Add completion-colors, menu-complete and no-bell inputrc presets
- Add sx-info to show what sx gave this shell
- Open a snippet in the Snippets tab when its name is double-clicked
- Pick the jump host from the other hosts with Ctrl-K
- List likely jump hosts first in the jump host picker

### Fixes

- Put the prompt's git and status code inside PS1 so new shells need no functions
- Show user@host in the built-in themes that only had the host
- Carry the sx-theme choice into the sx-sudo shell
- Use Ctrl keys on the Snippets and Profiles pages like Hosts
- Change the host profile with Ctrl-P so arrow keys cannot change it
- Preview a prompt first and apply it with Enter
- Make Esc go back one pane in Profiles
- Order the footer hints and show Tab on Hosts
- Apply inputrc snippets with bind one line at a time
- Highlight inputrc snippets and color them light blue
- Toggle a snippet in Profiles only from its checkbox
- Fill the Profiles snippet grid column by column

### Documentation

- Record the demo again and add screenshots for the README
- Restructure the README with a contents list and screenshots


## v0.3.0 - 2026-11-21

### Features

- Show the version with --version and in the TUI title
- Pick the identity file from the keys in ~/.ssh with Ctrl-K
- Use saved options from the command line, with --options <name>
- Size the host, target and profile columns to the terminal
- Add shell completion with sx completions
- Color the help text
- Show the config directory in the help text

### Fixes

- Keep the cursor on the host after a connection re-sorts the list
- Export the prompt helper functions so tmux panes find them
- Update last used for connections made from the command line

## v0.2.0 - 2026-11-21

- Per-host connection options in the TUI.
  `Ctrl-O` opens a form for the user, port, identity file, jump host and extra ssh arguments.
  `Enter` connects with them once, `Ctrl-S` saves them in `config.toml`.
  `~/.ssh/config` is never changed.
- A host can keep several named options, such as `root` or `deploy via bastion`.
  Add, rename, delete and switch them in the form, and pick one with `Ctrl-L` when connecting.
  New named options that you connect with straight away are saved.
- Typing `root@web` in the search box connects to the matching host as `root`, for that connection only.
- The options form and the picker take the mouse and can be dragged by their title bar.
- A new `invert_scroll` setting reverses the mouse wheel, for trackpads that scroll the wrong way.

## v0.1.0 - 2026-11-21

First release.

- `sx [ssh args] host` runs `ssh` so the remote bash starts with your own prompt and aliases.
  The rc travels inside `RemoteCommand`, so the server needs no `AcceptEnv` setting.
  Nothing is installed or written on the server.
- Snippets are files in `~/.config/sx/snippets`.
  The file name sets the kind: shell, `.vim`, `.tmux`, `.inputrc` or `.prompt`.
- Nine vim presets (`sx init --presets` adds the ones that are missing, switched off).
- Eleven prompt themes based on oh-my-zsh themes, with `fino` as the default.
- Profiles group snippets and a prompt. Each host gets a profile, extra snippets, or none.
- A TUI with Hosts, Snippets and Profiles pages: host list from `~/.ssh/config` and
  `known_hosts` with a source column, sorting, favorites, a per-host session history,
  a snippet editor with highlighting for bash, vim and PS1, and a live prompt preview.
- Ctrl-C while connecting aborts cleanly and removes the "connecting" line.
- Prebuilt binaries and install scripts for Windows, macOS and Linux.
