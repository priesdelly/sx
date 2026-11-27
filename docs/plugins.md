# Writing a plugin for sx

A plugin is a program that sx starts and talks to.
It can be written in any language.
This guide is for the person who writes one.
It grows with each thing a plugin can do.

## Contents

- [How sx talks to a plugin](#how-sx-talks-to-a-plugin)
- [The handshake](#the-handshake)
- [Messages](#messages)
- [Errors, limits and time](#errors-limits-and-time)
- [Trust and approval](#trust-and-approval)
- [The commands of the user](#the-commands-of-the-user)
- [Providing hosts](#providing-hosts)

## How sx talks to a plugin

A plugin is a command.
sx starts it, sends it requests, reads its replies, and stops it.
One run is short and keeps no state.

Each message is one line of JSON, ended by a newline.
sx writes requests on the plugin's stdin and reads replies from its stdout.
Every message has these fields:

- `v`: the version of the message format. It is `1` today.
- `id`: a number. A reply has the `id` of its request.
- `type`: the kind of message.

Fields that sx does not know are ignored, so a plugin can add its own.

The command is an argument list. sx never gives it to a shell.
A command such as `ssh box my-plugin` runs the plugin on another machine.
The lines then travel through ssh.

The plugin gets a short environment.
It has `PATH`, the home directory variables, `SX_PLUGIN_NAME`, `SX_PROTOCOL` and `SX_HOME` (the config directory of sx).
It does not get the rest of the environment of sx, for example `SSH_AUTH_SOCK`.

Write logs on stderr.
sx keeps the first 64 KiB of stderr to show to the user. It never reads stderr as messages.
Never write anything but messages on stdout.
A line before the first reply that does not start with `{` is skipped, so a login banner does no harm.
After the first reply, every line must be a message.

## The handshake

sx always sends `hello` first.

```json
{"v":1,"id":1,"type":"hello","sx_version":"0.6.0","protocols":[1],"transports":["stdio"]}
```

The plugin answers with the same `id`.

```json
{"v":1,"id":1,"type":"hello","protocol":1,"name":"inventory","version":"1.2.0","caps":["hosts"],"transports":["stdio"]}
```

- `protocol` is the version that the plugin chose from `protocols`. If sx does not know it, the run stops.
- `name` and `version` say what the plugin is.
- `caps` lists what the plugin can do.
  The user approves them.

A plugin may answer `hello` with an `error` message to refuse the run.

## Messages

Each request after `hello` gets one reply with the same `id`.
A plugin must answer the request types it does not know with an `error` whose `code` is `unsupported`.

### hosts

sx sends the host list as it is now:

```json
{"v":1,"id":2,"type":"hosts","hosts":[
  {"alias":"web1","hostname":"10.0.0.1","user":"deploy","port":2222,"source":"config"},
  {"alias":"db1","source":"known_hosts"}
]}
```

The plugin answers with the list it wants:

```json
{"v":1,"id":2,"type":"hosts","hosts":[
  {"alias":"web1","hostname":"10.0.0.1","user":"root","port":2222,"tags":["prod"],"meta":{"region":"eu"}},
  {"alias":"cloud1","hostname":"10.1.2.3"}
]}
```

Only `alias` is required. The fields of a host are:

| Field | Meaning |
|---|---|
| `alias` | The name that ssh gets. sx uses it to tell the hosts apart. |
| `hostname`, `user`, `port` | Passed to ssh. |
| `tags` | Words that the user can search for. |
| `meta` | Text fields that sx shows next to the host. |
| `source` | Where the host came from: `config`, `known_hosts` or the name of a plugin. sx sets it in what it sends. sx ignores it in what comes back. |

The answer can have `"stop":true` next to `hosts`.
sx then uses the list as the final one and does not ask the plugins after this one.

## Errors, limits and time

A plugin can answer any request with an error.

```json
{"v":1,"id":2,"type":"error","code":"internal","message":"the inventory is down"}
```

`code` is one of `bad_request`, `unsupported`, `internal` and `denied`.

sx stops the run and ends the plugin when:

- the plugin does not answer before the timeout,
- a line is longer than 4 MiB,
- a line is not valid JSON, has a type that sx does not know, or has the wrong `v` or `id`,
- the plugin ends or closes stdout before it answers.

When a run fails, sx tells the user and goes on. A broken plugin never stops sx from connecting.

## Trust and approval

A plugin is off until the user turns it on.
The user saves it in `config.toml` as a `[plugins.<name>]` table:

| Key | Meaning |
|---|---|
| `command` | The program and its arguments, as a list. |
| `enabled` | The plugin is used only when this is `true`. |
| `caps` | The capabilities that the user approved. |
| `approved_hash` | The hash of the content that the user approved. |
| `timeout_ms` | The time for one request. The default is 5000, the least is 100 and the most is 120000. |
| `pass_env` | Names of extra environment variables that the plugin may see. |

A plugin name has 1 to 32 characters: `a-z`, `0-9`, `-` and `_`. It does not start with `-` or `_`.

sx uses only the capabilities that the plugin offers in `hello` and the user approved.
If a plugin offers a new capability later, sx ignores it until the user approves it.

The content that goes to a server (snippets, profile and env data) has a hash.
sx computes it from the content. It never takes a hash from a plugin.
When the content changes, the hash differs from `approved_hash`.
The plugin then needs a new approval, and the old content stays in use until then.
A change to hosts or to their `tags` and `meta` does not need a new approval.

## The commands of the user

The user manages plugins with `sx plugin`:

| Command | What it does |
|---|---|
| `sx plugin add <name> -- <command> [args]` | Saves the plugin. It is off. |
| `sx plugin enable <name> [--yes]` | Starts the plugin once and shows its name, its version and its capabilities. It turns the plugin on when the user agrees. |
| `sx plugin status [name]` | Starts the plugin and shows what it offers and which capabilities are approved. It also shows the first lines of its stderr. |
| `sx plugin refresh` | Runs the chain of the plugins and saves what they changed. |
| `sx plugin move <name> <first, last, up or down>` | Changes the place of the plugin in the chain. |
| `sx plugin list` | Shows the saved plugins and if they are on. |
| `sx plugin disable <name>` | Turns the plugin off and forgets what the user approved. |
| `sx plugin remove <name>` | Deletes the saved plugin. |

`enable` and `status` run only the handshake.
Use `status` while you write a plugin: it shows an error with the reason when the plugin fails,
and it shows what the plugin wrote on stderr.

On Windows, sx starts the program that the first word of `command` names.
A program that is a script with no `.exe` name, such as a shim, must be started through its interpreter.
Give the full path of the interpreter, and the script as an argument.

## Providing hosts

To work on the host list, offer `hosts` in `caps` and answer the `hosts` request.
The user must approve `hosts` when they enable the plugin.
The user sees that the plugin can read and change the host list.

### The chain

sx reads the hosts from `~/.ssh/config` and `~/.ssh/known_hosts`.
Then it asks the plugins that are on, in the order that `sx plugin list` shows.
Each plugin gets the list that the plugin before it made.
The answer of a plugin is the whole list, so a plugin that wants to keep the hosts it got must send them back.
A plugin that only adds a host sends back the list it got, and the new host at the end.

How sx reads the answer:

- A host with an `alias` that was in the list is that host. A field that the item has replaces the field of the host.
  A field that the item does not have keeps its value.
- A host with a new `alias` is a new host. Its source is the name of the plugin.
- A host that was in the list and is not in the answer is removed.
- The order of the answer is the order of the list.
  The TUI sorts the list by the column that the user chose, so the order matters for plugins that come later.
- An item that is not valid, or an `alias` that comes twice, is left out. The first one counts.
- An answer with more than 10,000 hosts is refused as a whole.
- An empty answer removes every host.

A plugin can end the chain with `"stop":true`.
sx shows which plugin ended it in `sx plugin refresh` and in `sx plugin status`.

If a plugin fails (it does not start, it is too slow, it sends something that is not valid, or it answers with an error),
sx skips it, and the next plugin gets the list as it was.
sx then does not save the result of that run.
The list that was saved before stays, so a plugin that is down does not remove hosts.

### Connecting

sx connects to a host that a plugin added as `ssh -o HostName=<hostname> -l <user> -p <port> <alias>`.
It leaves out the options that the plugin did not set.
For a host from `~/.ssh/config` that a plugin changed, sx gives ssh only the fields that changed.
The arguments that the user typed come first, so they win.

sx leaves out an item when:

- the `alias` is empty, is longer than 255 characters, starts with `-`, or has a character other than letters, digits and `. _ - @ : % +`,
- the `hostname` or the `user` is not a safe word in the same way (a `hostname` may also have `[` and `]`),
- the `port` is `0`.

`tags` and `meta` are accepted, and sx does not use them yet.

### The saved list

sx saves what the plugins changed in `plugins/hosts.json` in its config directory.
It saves the hosts that were added, the fields that were changed, and the aliases that were removed.
It does not save the whole list.
When the user edits `~/.ssh/config`, the new hosts are there at once, and the plugins change them at the next refresh.
