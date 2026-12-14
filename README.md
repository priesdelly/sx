# sx

Use your own shell prompt and aliases on any server.

`sx` is a wrapper around `ssh`. Use it like `ssh`: `sx user@host`.
The remote bash then starts with your prompt and aliases.

`sx` installs and writes nothing on the server, and leaves nothing behind when the session ends.

![sx in action](demo/sx.gif)

## Contents

- [What you get](#what-you-get)
- [Install](#install)
- [Usage](#usage)
- [Run a command on many hosts](#run-a-command-on-many-hosts)
- [How it works](#how-it-works)
- [TUI](#tui)
- [Configurations](#configurations)
- [Snippet kinds](#snippet-kinds)
- [Front matter](#front-matter)
- [Prompt themes](#prompt-themes)
- [Snippet presets](#snippet-presets)
- [Commands on the server](#commands-on-the-server)
- [Environments](#environments)
- [Plugins](#plugins)
- [Terminal integration](#terminal-integration)
- [Limitations](#limitations)
- [Build](#build)
- [License](#license)

## What you get

- Your prompt and aliases on every server.
- Your `vim`, `tmux` and readline (`inputrc`) settings on the server too.
- A terminal UI.
- Built-in snippets and prompt themes. Edit them or write your own.
- Profiles that group snippets and a prompt, assigned per host.
- Environments that tag a host with a badge, a confirmation before you connect, and a guard for commands.
- The same arguments as `ssh`.

Quick start:

```sh
sx init                 # create the snippet presets and the default profile
sx user@host            # log in with your rc
sx                      # or open the TUI
```

`sx` needs `ssh` on your `PATH` and bash on the server.

## Install

Linux and macOS:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/vittee/sx/releases/latest/download/sx-ssh-installer.sh | sh
```

Windows (PowerShell):

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/vittee/sx/releases/latest/download/sx-ssh-installer.ps1 | iex"
```

You can also download an archive from the [releases page](https://github.com/vittee/sx/releases), or build `sx` yourself.

`sx` runs the `ssh` it finds on your `PATH`.
Linux and macOS ship it.
On Windows, turn on the optional feature "OpenSSH Client" (Settings, Apps, Optional features).

## Usage

```sh
sx                                                                   # open the TUI
sx [ssh args] <host>                                                 # like ssh, with your rc injected
sx <host> --options <name>                                           # use the options named <name>, saved for the host (Ctrl-O in the TUI)
sx --dry-run [ssh args] <host>                                       # print the ssh command, do not run it
sx --on <hosts> [--jobs <n>] [ssh args] -- <command>                 # run a command on many hosts at the same time
sx init [--presets]                                                  # create the snippet presets and the default profile, --presets adds the missing presets (off) and updates the older ones
sx plugin <list|add|enable|disable|remove|status|refresh|move|init> ...  # manage the plugins, see Plugins
sx completions <bash|zsh|fish|powershell|nushell>                    # print a completion script
sx completions --install [bash|zsh|fish|powershell|nushell] [--yes]  # set up shell completion (asks first)
sx --version                                                         # print the sx version (ssh's -V shows the ssh one)
```

When an interactive session ends with the ssh exit code 255 after at least 30 seconds, the connection broke.
sx then asks if it should connect again.
`Enter` or `y` connects to the same host with the same options.
Any other answer ends the session.
sx does not ask for a session with a remote command, or when its input is not a terminal.
A session that ends with 255 sooner means that ssh could not connect, so sx does not ask.
To change the 30 seconds, use `Ask to reconnect after` in the [Settings page](#settings-page), or put `reconnect_after` in `config.toml`.
`0` means sx never asks.

```toml
# config.toml

reconnect_after = 10
```

## Run a command on many hosts

`sx --on` runs one command on several hosts at the same time:

```sh
sx --on web1,web2,web3 -- uptime
```

`<hosts>` is a list of names separated by commas.
`env:<name>` adds every host of that [environment](#environments).
A host that is in two of these runs once.

Each line of output starts with the name of its host.
When all commands end, sx lists the hosts that did not end with 0.
The exit code of sx is 0 when every host ended with 0, and 1 otherwise.

- `--jobs <n>` sets how many hosts run at the same time.
  The default is 8.
- ssh options go before the `--`, as in `sx --on web1,web2 -p 2222 -- uptime`.
  The command is everything after the first `--`.
- Each host uses its own saved options and its own plugin arguments.
  The `before_connect` hooks of the plugins run for each host, and each run goes to the history.
- No password can be typed for a group, so ssh runs with `BatchMode`.
  A host that needs a password ends with an error.
- sx shows an escape code in the output as a replacement character.
- sx opens no shell and sends no rc, because a command is not a login.

If a host is in an environment that asks before connecting, sx asks one question for the whole group and names those hosts.
It asks the same when a command in the line matches a guarded command of an environment.
sx checks one command at a time, so it splits the line at `;`, `|`, `&` and a new line.
It does not ask when its input is not a terminal.
If `config.toml` cannot be read, sx stops, because it cannot know which hosts ask first.

## How it works

`sx` runs `ssh` with two extra options:

- `-o RequestTTY=force`
- `-o RemoteCommand=...` carries your rc, gzipped and base64-encoded, inside the command.<br>
  The command decodes it and starts `bash --rcfile <(...)`.<br>
  The shell reads the server's own `~/.bashrc` first, then yours.

While you are logged in, other users on the server can see the command in the process list,
so do not put secrets in snippets.

## TUI

- [Navigation](#navigation)
- [Hosts page](#hosts-page)
- [Snippets page](#snippets-page)
- [Profiles page](#profiles-page)
- [Envs page](#envs-page)
- [Plugins page](#plugins-page)
- [Settings page](#settings-page)

### Navigation

Keyboard and mouse both work.

While `sx` captures the mouse, the terminal cannot select text.
`F2` toggles mouse capture.
Most terminals also select text while you hold `Shift`.

If the wheel or trackpad scrolls the wrong way, turn on `Invert the mouse wheel` in the [Settings page](#settings-page).
You can also set `invert_scroll` in `config.toml`:

```toml
# config.toml

invert_scroll = true
```

### Hosts page

The Hosts page lists the servers you can connect to.
It reads them from `~/.ssh/config`, `~/.ssh/known_hosts` and the hosts you used before, and from the plugins that are on.
The `source` column shows which one a host came from, and for a plugin host it shows a `⊕` mark and the name of the plugin.

Type to filter the list.
A host with the exact name you typed is selected, and `Enter` connects to it.
For part of a name, nothing is selected, and `Enter` connects to the text you typed.
Press `Up` or `Down` to select a host from the list.
A host with the exact name you typed comes first.
Hosts that contain the text you typed come next, before looser matches.
Type `user@web` to filter on `web` and connect as `user`.
`Esc` first clears the host part and keeps `user@`.
A second `Esc` clears the whole search.
You can also type a host that is not in the list, and connect to it directly.

![The Hosts page](demo/screens/hosts.png)

#### Keys

- `Up` and `Down` move in the list.
- `Ctrl-P`, or a click on the profile column, picks a profile.
- `Ctrl-F`, or a click on the star, marks a favorite.
- `Ctrl-T`, or a click on the `env` column, tags the host with an environment.
- `Ctrl-E` picks the extra snippets.
- `Ctrl-O` edits the connection options.
- `Ctrl-L` picks one of the host's named options and connects with them.
- `Ctrl-S` cycles the sort column.
- `Ctrl-R` reverses the sort order.
- `Ctrl-D` deletes the selected host after a question.
  It works for a host that only the history knows, such as one you typed with a mistake.
  It removes the options and the favorite that you saved for the host, and its sessions from `history.tsv`.
  The key hint shows only for such a host.
  A host from `~/.ssh/config`, `~/.ssh/known_hosts` or a plugin stays in the list.

![The connection options form, with the jump host picker open](demo/screens/options.png)

In the connection options form, `Ctrl-Left` and `Ctrl-Right` switch between the named options of the host.
Named options have a `Profile` field.
When you connect with them, sx uses that profile instead of the profile of the host.
It takes a profile name, or `off` to send nothing, and `Ctrl-K` picks one from a list.
A profile that a plugin sets for the host still wins.
The default options have no such field: the profile of the host is their profile.
The `Ctrl-L` list shows the profile next to each named option.

The `Keep-alive` field takes a number of seconds.
sx passes it to ssh as `ServerAliveInterval`, so ssh sends a message that often and an idle session stays open.
`0` turns it off for that host.

To set one value for all hosts, use `Keep-alive` in the [Settings page](#settings-page), or put `keep_alive` in `config.toml`:

```toml
# config.toml

keep_alive = 30
```

A host's own field wins over this value.
A `ServerAliveInterval` in `~/.ssh/config` wins too.

When the terminal is tall enough, a history pane shows under the list.
It shows the last five sessions of the selected host: when, how long, how it ended.

### Snippets page

The Snippets page is where you create and edit snippets.
A snippet is a small file that `sx` sends to the server, such as aliases, vim and tmux settings, key bindings and prompts.

![The Snippets page](demo/screens/snippets.png)

The editor colors shell, vim and inputrc syntax.
A snippet that sets `PS1`, and every `.prompt` snippet, also gets a prompt preview underneath.

`Ctrl-S` saves the snippet and keeps the editor open.
`Esc` leaves the editor.
When the snippet has changes that you did not save, `sx` asks whether to save them before it leaves the editor, switches page or quits.

### Profiles page

Each profile has its own prompt and snippets.

![The Profiles page](demo/screens/profiles.png)

#### Keys

- `Ctrl-N` creates a profile.
- `Ctrl-Y` copies the selected profile.
- `Ctrl-D` deletes it.
- `Ctrl-G` makes it the default.
- `Ctrl-E` edits the selected prompt theme.

A profile from a plugin shows in the list in the same page, in another color, with the name of the plugin in front of its name.
You cannot change it or delete it.
`Ctrl-Y` copies it to a profile of your own, and you can change the copy.

### Envs page

The Envs page is where you make and edit environments.
The host name patterns of an environment suggest its tag in the host list.

![The Envs page](demo/screens/envs.png)

#### Keys

- `Ctrl-N` creates an environment.
- `Ctrl-Y` copies the selected environment.
- `Ctrl-R` renames it.
- `Ctrl-D` deletes it.

An environment from a plugin shows in the list in the same page, in another color, with the name of the plugin in front of its name.
You cannot change it, rename it or delete it.
`Ctrl-Y` copies it to an environment of your own, and you can change the copy.

### Plugins page

The Plugins page lists the plugins in the order they run.

![The Plugins page](demo/screens/plugins.png)

> `sx` waits for the plugin while it shows the review.
>
> When the TUI starts, sx asks the plugins for their hosts and content in the background.
> A slow plugin makes the page wait.

### Settings page

The Settings page holds the options that are for all hosts.
The tab is a gear at the far right of the tab bar.
`Up` and `Down` choose an option.
Each change is saved at once.

- `Invert the mouse wheel` reverses the wheel in the TUI.
- `Keep-alive` is the number of seconds between the keep-alive messages.
  `Space` and `Right` go to the next value, and `Left` to the previous one.
  A value that you wrote in `config.toml` stays, and the next step goes on from it.
- `Ask to reconnect after` is the number of seconds a session must last before sx asks to [connect again](#usage) when the connection breaks.
  `never` turns the question off.

## Configurations

`sx` keeps its files in `$SX_HOME`, or `~/.config/sx` when it is not set:

- `config.toml` holds the profiles (snippets and prompt theme), the default profile, each host's profile,
  extra snippets, connection options, favorites and last-used times.
- `history.tsv` has one line per session (time, host, seconds, outcome). `sx` keeps the newest 1000.
- `snippets/` holds the snippets.

A host gets its profile's snippets, minus the ones it leaves out, plus its own extras.
`sx` sends each one once, in name order, so the file names control the order.
The prompt theme comes after the snippets, so it overrides any `PS1` that a snippet sets.
A new setup uses the `fino` theme.

## Snippet kinds

The file extension sets the kind of a snippet.
`sx` passes `.vim`, `.tmux` and `.inputrc` snippets to the program through process substitution, so nothing is written on the server.

| Name | Effect on the server |
|---|---|
| `x.sh` (or just `x`) | Sourced as shell |
| `x.vim` | `vim` and `nvim` run with `-u` on this text. Enabled `.vim` snippets join in name order, and a later name wins |
| `x.tmux` | `tmux` runs with `-f` on this text. Enabled `.tmux` snippets join in name order |
| `x.inputrc` | Sets key bindings and settings of readline, the line editor of bash |
| `x.prompt` | A prompt theme |

## Front matter

A snippet can start with a front matter block.
`sx` reads it and never sends it to the server.
The block starts and ends with a line of three dashes, and each line in it is `key: value`:

```
---
description: Colored ls and a few aliases
---
alias ll='ls -l'
```

| Key | Snippets | Value |
|---|---|---|
| [`description`](#description) | All | A short text |
| [`version`](#version) | Built-in presets | `major.minor` |
| [`nerd-font`](#nerd-font) | `.prompt` | Boolean, optional |

`sx` ignores other keys.

### `description`

Profiles shows it on the bottom border of the Snippets box.
Without a front matter block, the description is the first line, when it is a comment (`#`, or `"` in `.vim` files).

### `version`

`sx init --presets` adds the presets that are missing.
It replaces a preset whose `version` is older than the built-in one, so fixes reach you but you lose your edits.
It leaves a copy alone when the copy has no `version`, a `version` that is not `major.minor`, or a newer `version`.

Write your own snippets under another name.
To get a built-in preset back, delete its file.

### `nerd-font`

A boolean: `yes` or `no`.
Use `yes` when the theme needs a Nerd Font, and Profiles notes it in the preview.

## Prompt themes

### Built-in themes

The built-in themes come from [oh-my-zsh](https://ohmyz.sh/) and [oh-my-posh](https://ohmyposh.dev/docs/themes) themes.
The four `catppuccin-` themes (`latte`, `frappe`, `macchiato` and `mocha`) use the colors of the [Catppuccin](https://catppuccin.com/palette/) flavors.
They share the layout of the `dracula` theme.
Most need a [Nerd Font](https://www.nerdfonts.com/) for their arrows and icons, and a terminal with truecolor for their `#rrggbb` colors.
The preview in Profiles says which ones a theme needs.

### Your own themes

A theme of your own is a `.prompt` snippet.
Create one in the Snippets page, or edit a built-in theme to get a copy.
It then shows in the theme list in Profiles.

### Switch theme on the server

Run `sx-theme <name>` on the server to try a theme without reconnecting.
It offers the profile's own theme and the themes you ticked for the profile in Profiles.

### Job count

When the shell has background jobs or stopped jobs, the prompt shows a down arrow and their number.
This works with every theme, and it has no switch.
The number counts both kinds, as `%j` does in zsh.
It goes away when no job is left.

The count sits right before the prompt symbol, next to the badge of an environment.
A shell that did not get it from `sx`, for example the one that `sudo -i` starts, shows nothing.

## Snippet presets

`sx init` creates the presets.
All of them are off. Enable the ones you want in Profiles.

### Shell presets

| Preset | What it gives you |
|---|---|
| `20-aliases` | `ll`, `la` and `gs` for `ls -alF`, `ls -A` and `git status`.<br> The default profile enables it |
| `colorterm` | Sets `COLORTERM=truecolor`, so `vim` and `less` use 24-bit color.<br> Enable it only if your terminal supports it (Windows Terminal, iTerm2, kitty and WezTerm do) |
| `no-history` | `unset HISTFILE`, so this shell writes no history file. Up-arrow history still works |
| `man-colors` | Colored man pages. `less` keeps colors and ignores case in searches |
| `cmd-colors` | Color for `ls`, `grep` and `diff`, only where the server supports it |
| `dir-keys` | `Alt-Up` goes to the parent directory.<br> `Alt-Left` and `Alt-Right` go back and forward through the directories you visited.<br> These keys clear the command you were typing. `Ctrl-Y` pastes it back |
| `utf8` | Sets a UTF-8 locale when the shell is not in one and the server has one. Box drawing and accents then show |

### Inputrc presets

`.inputrc` presets set readline key bindings and settings for typing, history and Tab completion.

| Preset | What it gives you |
|---|---|
| `completion-colors.inputrc` | Tab completion lists use the colors of your `LS_COLORS` and highlight the part you typed.<br> Enable `cmd-colors` too if the server has no `LS_COLORS` |
| `history-search.inputrc` | Up and Down search the history for what you typed so far |
| `keys-fix.inputrc` | `Home`, `End`, `Delete` and `Ctrl-Left/Right` work on every server |
| `menu-complete.inputrc` | `Tab` cycles through the matches and `Shift-Tab` goes back |
| `no-bell.inputrc` | No beep or window flash when a completion fails or the cursor hits an edge |
| `sudo-esc.inputrc` | `Esc` twice puts `sudo` in front of the command line (emacs keys only: in vi mode `Esc` leaves insert mode).<br> It also cuts the wait for a key sequence from 500 to 100 ms (`keyseq-timeout`), so `Esc Esc` does not lag |

### Vim presets

| Preset | What it sets |
|---|---|
| `vim-basic` | Syntax, filetype indent, line numbers, ruler, incremental and highlighted search |
| `vim-recommended` | Everything in `vim-basic`, plus smart-case search, scroll margin, whitespace markers, split directions and `j`/`k` on screen lines.<br> `Enter` clears the highlight |
| `vim-indent-2`, `vim-indent-4` | Spaces for indenting |
| `vim-indent-tabs` | Real tabs, 8 wide |
| `vim-mouse` | Mouse and system clipboard |
| `vim-keys` | Space as leader, `jk` for Esc, `Ctrl-h/j/k/l` between windows, a few leader mappings |
| `vim-dark` | Dark background and the `desert` color scheme |
| `vim-no-traces` | No swap, backup, undo or viminfo files on the server |

## Commands on the server

### `sx-theme` (`sxt`)

![sx-theme previews the themes you chose on the server](demo/screens/sx-theme.png)

`sx-theme <name>` tries another theme without reconnecting.

`sx-theme` with no argument previews the themes it offers.
These are the profile's own theme and the ones you tick with `Space` in the Prompt box of the Profiles page.
`sx` sends no other theme, so each one you tick makes the payload bigger.
A profile with no ticked theme offers only its own.

`sx-theme -l` lists the names, and the preview shows them, in A-Z order.
A theme you pick lasts until you exit.

### `clip`

`clip` puts text in the clipboard of the machine you are sitting at.
Pass the text as arguments, or pipe it in: `cat ~/.ssh/id_ed25519.pub | clip`.

Inside tmux, add `set -g set-clipboard on` to your tmux config.

### `sx-info`

`sx-info` shows:

- the `sx` version and the server
- the environment and its guarded commands, when it has a guard
- what `sx` set up in this shell: the profile, the prompt theme and the snippets
- the bash version
- the payload size, which is the compressed setup that `sx` sent

`sx-info` colors the names when the output is a terminal, unless `NO_COLOR` is set.

### `sx-sudo`

`sx-sudo [user]` opens a shell as that user, root by default, with your setup.

After `sudo -i` you are in root's own shell, with none of your prompt and aliases.

### `sx-tmux`

`sx-tmux` takes the same arguments as `tmux`, for example `sx-tmux new -s work` or `sx-tmux attach`.

A window in plain `tmux` starts a bash that reads only the server's own files.
It has none of your prompt, aliases or `sx-*` commands.
Use `sx-tmux` instead of `tmux` to get your setup in every window.

> A tmux server that is already running keeps its own shells, so quit it first (`tmux kill-server`).

### `sx-zsh`

`sx-zsh` starts zsh with your prompt, translated from bash.

**What works**

- Your prompt, translated from the bash.
- The environment badge.
- The window title.

**What does not work**

- Your aliases and functions.
- The server's own zsh setup and your `~/.zshrc`, so no plugins, no `compinit` completion and no saved history.
- The `sx-*` commands, the `sx-theme` themes and the guard. They belong to the bash shell.

**Caveats**

- A prompt that runs a bash function, such as one that shows the git branch, does not work in zsh.
  The translation keeps a `$(...)` as text. It runs in zsh, where that function does not exist.
- The translation doubles a `%` inside such a `$(...)`, so the command sees the wrong text.
- An escape the translation does not know loses its backslash and stays as plain text.

## Environments

An environment is a tag for a host.

Each environment has a switch for each feature:

- `badge` shows the label text in the color of the environment, in the prompt, right before the `$` or `#`.
- `title` shows the label text in the window title.
- `confirm` asks for confirmation before `sx` connects to the host. A shell with no terminal, such as a script, skips the question.
- `guard` asks for confirmation before a command on your list runs on the server.

An environment color can be a name, a number from 0 to 255, or `#rrggbb`.
`sx` checks whether your terminal shows 24-bit colors, and a `#rrggbb` color uses the nearest of the 256 colors when it does not.
Set the environment variable `SX_TRUECOLOR` to `1` or `0` to choose by hand.

### Guard

The guard asks for confirmation before a command on your list runs on the server.<br>
You write the list as command patterns.<br>
When a command you type matches a pattern, `sx` shows the command and asks whether to run it.

#### Rules

Write the patterns in the Envs form, separated by commas.
A pattern can use two wildcards:

- `*` is any text, including no text.
- `?` is exactly one character.

A pattern must match the whole command, from the first character to the last.
Add `*` at the end to match the arguments:

| Pattern | Matches | Does not match |
|---|---|---|
| `reboot*` | `reboot`, `reboot now` | `sudo reboot` |
| `rm -r*` | `rm -rf /tmp/x`, `rm -r dir` | `rm file` |
| `dd *of=/dev/*` | `dd if=a.img of=/dev/sda` | `dd if=a.img of=a.bin` |
| `git push*--force*` | `git push --force`, `git push origin main --force` | `git push` |
| `systemctl restart ?ginx` | `systemctl restart nginx` | `systemctl restart apache` |

> A pattern cannot contain a comma, because a comma separates the patterns.

#### What the guard checks

`sx` matches each command you type as written, after aliases.
`a && b` counts as two commands.

The guard checks only what you type at the prompt, and it checks the text as you typed it.
It guards against slips, and it does not stop a command on purpose:

- A command typed in another form is not caught. For `rm`, the forms `\rm` and `"rm"` get past the guard.
- A command inside a script or a function is not checked.

The guard needs bash 4.1 or newer on the server.
It uses the bash `DEBUG` trap, so a `DEBUG` trap that the server's own rc sets stops working.

## Plugins

A plugin is a program that sx starts and talks to.
It can be written in any language.
The command can also run the program on another machine, for example `ssh box my-plugin`.
[docs/plugins.md](docs/plugins.md) is the guide for people who write a plugin.

```sh
sx plugin add -- <command> [args]         # start a plugin, show what it offers, and save it as on if you agree
sx plugin add --url <url> [--token <token>]  # start a plugin that is a server at a URL, show what it offers, and save it as on if you agree
sx plugin enable <name>                    # turn on a saved plugin that is off, after you read what it offers
sx plugin status [name]                    # start it and show what it offers
sx plugin refresh                          # ask the plugins for the host list now
sx plugin move <name> <first|last|up|down> # change the order in which the plugins run
sx plugin list                             # show the saved plugins and if they are on
sx plugin disable <name>                   # turn it off and forget what you approved
sx plugin remove <name>                    # delete it
```

A plugin has a name of the form `namespace.name`, and the plugin gives it.
The namespace says who made the plugin, so two plugins do not clash.
`sx plugin add` saves the plugin under that name, and `--name` chooses another one.
It starts the plugin and shows what it offers, and it saves the plugin only when you agree.

`init` writes a small example project and says how to add it.
The Python example is a uv project, and the Node example is a TypeScript project.
Both add a host and a snippet.
The second word is the transport, and the default is `stdio`.
With `websocket`, the example is a server, and `init` says how to start it and which URL to add.
The examples are in `examples/plugins/<language>/<transport>/`.
The Plugins page of the TUI does the same.
`add` and `enable` ask you first, and `--yes` skips the question.
A plugin that you turn off is off until you turn it on again.
sx uses only what you approved.
If a plugin offers more later, sx ignores it until you enable the plugin again.
sx also remembers the name that the plugin gave when you approved it.
A plugin that answers with another name is not used until you enable it again.
sx runs the command without a shell.
The plugin gets a short environment, and the names in `pass_env` of its `[plugins.<name>]` table in `config.toml`.
A plugin that fails never stops a connection.

### Snippets from a plugin

A plugin can give snippets.
When you enable the plugin, sx shows each snippet with its size, and you approve the text.
sx keeps the approved text in the `plugins` folder of the config directory.
It never writes it to `snippets/`.

A snippet of a plugin shows on the Snippets page and on the Profiles page as `<plugin>/<snippet>`.
You turn it on for a profile or for a host like any other snippet.
It is read-only.
To change it, copy it with `Ctrl-Y` on the Snippets page.
The copy is a snippet of your own.

`sx plugin refresh` asks the plugin again.
If the text is not the text that you approved, sx keeps the approved text in use.
`sx plugin list` and `sx plugin status` tell you that the text changed.
Run `sx plugin enable <name>` to read the new text and approve it.

A plugin can have 500 snippets and 8 KiB of text.
sx refuses the whole answer when a snippet name is not valid or comes twice.
When you disable or remove a plugin, its snippets are gone, and a profile that lists one sends nothing for it.

### Profiles from a plugin

A plugin can give profiles.
A profile of a plugin chooses a prompt and a list of snippets, like a profile of your own.
sx shows each profile when you enable the plugin, and you approve them with the snippets.

A profile of a plugin is named `<plugin>/<name>`, and it is read-only.
Pick it for a host with `Ctrl-P` on the Hosts page, as you pick any profile.
sx does not write it to `config.toml`.
If the plugin is disabled or removed, a host that used its profile goes back to the default profile.

In a profile of a plugin, a snippet name with no `/` means a snippet of the same plugin.
A `.prompt` name in the prompt works the same way.
A prompt name of another kind is a built-in theme.

`sx plugin refresh` and `sx plugin status` check the profiles together with the snippets.
A plugin can have 100 profiles, and a profile can have 200 snippet names.

### Environments from a plugin

A plugin can give environments.
An environment of a plugin has the same settings as one of your own: a badge, a title, a question before you connect, and guarded commands.
sx shows each environment when you enable the plugin, with the commands it guards, and you approve them.

An environment of a plugin is named `<plugin>/<name>`, and it is read-only.
Tag a host with it with `Ctrl-T` on the Hosts page, as you tag a host with any environment.
sx also suggests it for a host whose name matches one of its patterns.
sx does not write it to `config.toml`.
If the plugin is disabled or removed, a host tagged with its environment has no environment.

`sx plugin refresh` and `sx plugin status` check the environments together with the snippets and the profiles.
A plugin can have 100 environments, and an environment can have 200 patterns, features or guarded commands.

### Hosts from a plugin

A plugin can change the host list.
sx builds the list from `~/.ssh/config`, `~/.ssh/known_hosts` and the hosts you used before.
Then it sends the list to each plugin that is on, one after the other.
A plugin answers with the list it wants.
It can add hosts, remove them, change them and put them in another order.
The next plugin gets the list that the one before made.
A plugin can also end the chain, and then the plugins after it are not asked.

When you enable a plugin, sx says that it can read and change your host list.
A plugin sees the name, the host name, the user and the port of every host.

sx keeps no copy of the host list.
It asks the plugins each time it needs the list: when the TUI starts, when you connect to a host that a plugin gave, and for shell completion.
The TUI shows your own hosts first, and the list that the plugins made when they answer.
It asks each plugin once, and the one answer holds the hosts and the content.
A plugin that is slow keeps its own cache.
`Ctrl-R` and `sx plugin refresh` tell the plugins to skip that cache.
If a plugin fails, sx skips it for that run, and its changes to the list are not there.

A host from a plugin connects like any other host.
sx gives ssh the host name, the user and the port that the plugin set.
Your own ssh arguments come first, so they win.
In the `source` column, a host that a plugin added shows the name of the plugin.

A plugin can also give a host tags and facts, such as a role or an instance id.
The search box on the Hosts page matches a tag and the value of a fact, without regard to case.
The Hosts page shows the tags and the facts of the selected host in one line above the history.
Plugins cannot add a column to the Hosts page.

The order of the plugins is the order that `sx plugin list` shows.
A new plugin goes last.
`sx plugin move <name> <first|last|up|down>` changes the order.

sx leaves out a host with a name that ssh could read as an option, or with a host name, user or port that is not valid.
sx takes at most 10,000 hosts from one plugin.

### Connection hooks

A plugin can take part in a connection.
sx tells it which host you connect to, before ssh starts, and again when ssh ends.
The plugin sees the name, the host name, the user, the port, the environment and the source of that host.
It does not see your ssh arguments.

Before ssh starts, a plugin can refuse the connection, and it gives a reason that sx shows.
It can also add ssh options for this connection.
sx allows `-o` with an option that does not run a program, and `-J`, `-L`, `-R`, `-D`, `-i`, `-p` and `-l`.
sx leaves out the rest and says so.
It adds the options just before the host name, so the options that you type win.
After ssh ends, a plugin gets the exit code and how long the session took.

A hook runs for `sx <host>` and for a connection from the TUI.
A hook that fails, or does not answer in time, never stops the connection.
sx shows a warning and goes on.
Only an answer that refuses the connection stops it.

### A plugin at a URL

A plugin can also be a WebSocket server that is already running.
sx starts nothing for it.
Add it with `--url`, and give the token with `--token` if the server needs one.
In the TUI form you type the token in a field.
sx saves that token in `config.toml` in a sealed form, with a random key that it makes in `plugins/secret.key`.
The key is on the same disk, so this keeps the token out of plain text and does not stop someone who can read both files.
sx sends the token as a bearer token when it connects.
An address that starts with `wss://` works for any host, and `ws://` works for this machine only.
You approve the address when you enable the plugin, and a plugin whose address changed is not used until you enable it again.

### A plugin that keeps running

By default sx starts a plugin for each run and ends it afterwards.
A plugin that is slow to start can ask to stay running instead.
When you enable the plugin, sx says that it keeps running, and you approve that with the rest.
sx then starts the process once and sends it the later requests.
In the TUI, one process serves the whole session.
For `sx <host>`, the hook before ssh and the hook after it use the same process.
sx ends the process when it ends or when you turn the plugin off.
It also ends the process when a request gets no answer in time, and starts a new one for the next request.

## Terminal integration

`sx` talks to your terminal in two ways: the window title and the prompt marks.
Both are on by default.
Turn each one off per profile, in the Terminal box on the Profiles page.

The `[sx]` title on your own machine, while the TUI is open, is not affected.

### Window and tab title

`sx` puts `[sx]` in the title of your terminal window or tab, so you can tell which one it is running in.
For a host with an environment, the title also shows the label of the environment.

### Prompt marks

The server also marks where each prompt, command and output starts and ends.

A terminal that understands the marks can jump from one prompt to the next, select the output of one command,
and show failed commands.

The output and exit status marks need bash 4.4 or newer.

## Limitations

- The server must run bash. zsh and fish rc files are not supported, `sx-zsh` only gives zsh your prompt.
- If bash, `base64 -d` or `gunzip` is missing on the server,
  you get the plain login shell and a one-line message that gives the reason.
- A payload over about 28 KB (encoded) triggers a warning.
- Hosts that appear only as hashed entries in `~/.ssh/known_hosts` are not listed.
  When `HashKnownHosts` is on (the default on some systems), ssh stores a host as `|1|salt|hash` instead of its name.
  A hash cannot be turned back into a name.
  Hosts from `~/.ssh/config` are always listed.
  To reach a hashed host, type its name in the search box and press `Enter`, or add a `Host` entry for it in `~/.ssh/config`.

## Build

```sh
cargo build --release   # binary: target/release/sx
cargo test
```

## License

[MIT](LICENSE)

Some prompt themes are based on oh-my-zsh and oh-my-posh themes, and four use the Catppuccin colors, see [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
