# Writing a plugin for sx

A plugin is a program that sx starts and talks to.
It can be written in any language.
This guide is for the person who writes one.
It grows with each thing a plugin can do.

## Contents

- [A first plugin](#a-first-plugin)
- [How sx talks to a plugin](#how-sx-talks-to-a-plugin)
- [The handshake](#the-handshake)
- [Messages](#messages)
- [Errors, limits and time](#errors-limits-and-time)
- [Trust and approval](#trust-and-approval)
- [The commands of the user](#the-commands-of-the-user)
- [Providing hosts](#providing-hosts)
- [Providing snippets](#providing-snippets)
- [Providing profiles](#providing-profiles)
- [Providing environments](#providing-environments)
- [Connection hooks](#connection-hooks)
- [Staying running](#staying-running)
- [A plugin at a URL](#a-plugin-at-a-url)
- [Versions and other transports](#versions-and-other-transports)
- [Encodings](#encodings)
- [The Node package](#the-node-package)
- [Advice for authors](#advice-for-authors)

## A first plugin

Copy an example from `examples/plugins/<language>/<transport>/` in the repository.
There is one for Python and one for Node, each as a command (`stdio`) and as a server at a URL (`websocket`, see [A plugin at a URL](#a-plugin-at-a-url)).
The Python example is a [uv](https://docs.astral.sh/uv/) project.
The Node example is a TypeScript project that uses ES modules.
Node 22.18 or later runs the TypeScript file as it is, so the plugin needs no build step.
For Node, the package [`sx-plugin-sdk`](#the-node-package) has the types and the code that runs a plugin.
Each example offers `hosts` and `snippets`.
It sends back every host that sx sent, adds one host named `example1`, and gives one snippet.

The README of each example says how to start it and how to add it.
For example:

```sh
sx plugin add -- uv run --directory ./python/stdio main.py
```

To test a plugin by hand, run it and type the messages of the protocol, one line at a time.
sx sends `hello` first, then the requests, and each answer is one line with the same `id`.

## How sx talks to a plugin

A plugin is a command.
sx starts it, sends it requests, reads its replies, and stops it.
One run is short and keeps no state, unless the plugin asks to stay running (see [Staying running](#staying-running)).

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
A plugin can also be a server at a URL (see [A plugin at a URL](#a-plugin-at-a-url)).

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
{
  "v": 1,
  "id": 1,
  "type": "hello",
  "sx_version": "0.6.0",
  "protocols": [1],
  "transports": ["stdio"],
  "encodings": ["json", "msgpack"]
}
```

The plugin answers with the same `id`.

```json
{
  "v": 1,
  "id": 1,
  "type": "hello",
  "protocol": 1,
  "name": "acme.inventory",
  "version": "1.2.0",
  "caps": ["hosts"],
  "transports": ["stdio"]
}
```

- `protocol` is the version that the plugin chose from `protocols`. If sx does not know it, the run stops.
- `name` and `version` say what the plugin is.
  The name has the form `namespace.name`, for example `acme.inventory`: the namespace says who made the plugin, so two authors do not clash.
  Each part has `a-z`, `0-9` and `-`, and one dot is between them.
  sx saves and shows the plugin under this name, and refuses a plugin that has no namespace.
- `encoding` is the encoding of the messages after `hello`. It is optional, and the default is `json` (see [Encodings](#encodings)).
- `caps` lists what the plugin can do.
  The user approves them.

A plugin may answer `hello` with an `error` message to refuse the run.

## Messages

Each request after `hello` gets one reply with the same `id`.
A plugin must answer the request types it does not know with an `error` whose `code` is `unsupported`.

### sync

sx asks for everything that the plugin gives in one message.
It sends the host list as it is now, and whether the user asked for new data:

```json
{
  "v": 1,
  "id": 2,
  "type": "sync",
  "fresh": false,
  "hosts": [
    {
      "alias": "web1",
      "hostname": "10.0.0.1",
      "user": "deploy",
      "port": 2222,
      "source": "config"
    },
    {
      "alias": "db1",
      "source": "known_hosts"
    }
  ]
}
```

The plugin answers with the list it wants, and with its snippets, profiles and environments:

```json
{
  "v": 1,
  "id": 2,
  "type": "sync",
  "hosts": [
    {
      "alias": "web1",
      "hostname": "10.0.0.1",
      "user": "root",
      "port": 2222,
      "tags": ["prod"],
      "meta": {
        "region": "eu"
      }
    },
    {
      "alias": "cloud1",
      "hostname": "10.1.2.3"
    }
  ],
  "snippets": [
    {
      "name": "deploy-aliases",
      "content": "alias deploy='make deploy'\n"
    }
  ],
  "profiles": [
    {
      "name": "ops",
      "snippets": ["deploy-aliases"]
    }
  ],
  "envs": [
    {
      "name": "live",
      "label": "LIVE",
      "color": "red",
      "patterns": ["web*"],
      "features": ["badge", "title", "confirm", "guard"],
      "guard": ["rm -r*"]
    }
  ]
}
```

A plugin that gives data from a server can read the server once for the whole answer, and keep the result in one cache.
This is why sx asks for all the parts in one message.
sx sends one `sync` request to each plugin, and uses every approved part of the answer.
A plugin that gives both hosts and content gets one request, not two.

- `fresh` is `true` when the user asked for new data: `Ctrl-R` on the Plugins page, or `sx plugin refresh`.
  The plugin must then skip its cache and read its source again.
  When `fresh` is `false` or left out, for example when the TUI starts or the user connects, the plugin may answer from its cache.
  sx keeps no cache of the host list, so the plugin does the caching.
  What the cache keeps, and for how long, is the choice of the plugin.
- A part that the plugin leaves out is not given.
  If `hosts` is left out, sx keeps the host list as it was. An empty list `[]` removes every host.
  Snippets, profiles and environments that are left out count as none.
- sx uses only the parts that the user approved (see [Trust and approval](#trust-and-approval)).
  A part that the user did not approve is ignored.
- The answer can have `"stop":true` next to `hosts`.
  sx then uses the list as the final one and does not ask the plugins after this one for hosts.
  It still asks them for their snippets, profiles and environments, and it sends them an empty `hosts` list.
- If the snippets, the profiles or the environments are not valid, sx refuses all three and keeps what it saved before.
  sx drops a host that is not valid, and keeps the others.

### The hosts

Only `alias` is required. The fields of a host are:

| Field | Meaning |
|---|---|
| `alias` | The name that ssh gets. sx uses it to tell the hosts apart. |
| `hostname`, `user`, `port` | Passed to ssh. |
| `keepalive` | Seconds between keep-alive messages. sx passes it to ssh as `ServerAliveInterval`. `0` turns keep-alive off for the host. |
| `tags` | Words about the host, such as a role or a region. The search box of the Hosts page matches them. |
| `meta` | Facts about the host, as text: a map from a key to a value. The search box matches the values. |
| `profile` | The profile of the host, for example `<plugin>/<name>` for a profile of the plugin. sx enforces it. See [Setting the profile and the environment](#setting-the-profile-and-the-environment). |
| `env` | The environment of the host. sx enforces it in the same way. |
| `snippets` | Snippets that the host always gets. They go after the snippets of its profile, and the user cannot take them off. Only snippets of the plugin itself count: `<plugin>/<name>`. |
| `source` | Where the host came from: `config`, `known_hosts`, `history` or the name of a plugin. sx sets it in what it sends. sx ignores it in what comes back. |

### The snippets

| Field | Meaning |
|---|---|
| `name` | Letters, digits, `-`, `_` and `.`, and it does not start with `.`. The ending says the kind, as for a snippet of the user: `.vim`, `.tmux`, `.inputrc` and `.prompt`. Any other name is shell. |
| `content` | The text. It can start with front matter, as a snippet of the user can. |



### The profiles

| Field | Meaning |
|---|---|
| `name` | The name of the profile, with the same characters as a snippet name. |
| `snippets` | The snippets that the profile sends. A name with no `/` is a snippet of this plugin. `<plugin>/<name>` is a snippet of any plugin. A snippet of the user cannot be named here. |
| `prompt` | The prompt. A name that ends in `.prompt` is a prompt snippet of this plugin. Any other name is a built-in theme. Leave it out to keep the prompt of the server. |
| `themes` | The themes that `sx-theme` can switch to. The names work as in `prompt`. |
| `title`, `marks` | Both are `true` when left out. |



### The environments

| Field | Meaning |
|---|---|
| `name` | The name of the environment, with the same characters as a snippet name. |
| `label` | The text of the badge and the title. When it is empty, sx uses the name in capitals. sx keeps only plain characters, 16 at most. |
| `color` | A color name, a number from 0 to 255, or `#rrggbb`. The default is `white`. |
| `patterns` | Host name patterns that suggest this environment. `*` is any text and `?` is one character. |
| `features` | `badge` and `title` show the label on the server. `confirm` asks before the user connects. `guard` asks before the commands in `guard` run. The default is `badge` and `title`. |
| `guard` | Command patterns for the `guard` feature, matched against the whole command. |

### before_connect

sx sends this before it starts ssh, when the plugin offers `hook.before_connect`:

```json
{
  "v": 1,
  "id": 2,
  "type": "before_connect",
  "host": "web1",
  "hostname": "10.0.0.1",
  "user": "deploy",
  "port": 22,
  "env": "live",
  "source": "config"
}
```

`host` is the name of the host.
The other fields are there when sx knows them.
`env` is the name of the environment of the host, and `source` is `config`, `known_hosts`, `history` or the name of a plugin.
sx never sends the ssh arguments of the user.

The plugin answers:

```json
{
  "v": 1,
  "id": 2,
  "type": "before_connect",
  "action": "allow",
  "ssh_args": ["-o", "ServerAliveInterval=30"]
}
```

| Field | Meaning |
|---|---|
| `action` | `allow` or `block`. |
| `reason` | With `block`: the text that sx shows to the user. sx removes control characters and keeps 200 characters. |
| `ssh_args` | With `allow`: ssh arguments for this connection. |
| `profile`, `env` | With `allow`: the profile and the environment for this connection. sx enforces them in the same way as the fields of a host. See [Setting the profile and the environment](#setting-the-profile-and-the-environment). |
| `snippets` | With `allow`: snippets of the plugin itself that this connection must get. See [Forcing snippets](#forcing-snippets). |

sx runs this hook before it builds the rc that it sends, so the answer can change what the rc holds.

### after_disconnect

sx sends this when ssh has ended, to a plugin that offers `hook.after_disconnect`:

```json
{
  "v": 1,
  "id": 2,
  "type": "after_disconnect",
  "host": "web1",
  "exit_code": 0,
  "duration_ms": 93000
}
```

The plugin answers:

```json
{
  "v": 1,
  "id": 2,
  "type": "after_disconnect"
}
```

sx does not use the answer.
`exit_code` is 130 when the user stopped the connection with Ctrl-C.

## Errors, limits and time

A plugin can answer any request with an error.

```json
{
  "v": 1,
  "id": 2,
  "type": "error",
  "code": "internal",
  "message": "the inventory is down"
}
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
| `url` | The address of a plugin that is a WebSocket server. A plugin has a `command` or a `url`, and not both. |
| `token` | With a `url`: the token, sealed by sx. `sx plugin add` and the TUI form write it. |
| `enabled` | The plugin is used only when this is `true`. |
| `caps` | The capabilities that the user approved. |
| `approved_hash` | The hash of the content that the user approved. |
| `approved_name` | The name that the plugin gave in `hello` when the user approved it. |
| `approved_url` | The `url` that the user approved. |
| `timeout_ms` | The time for one request. The default is 5000, the least is 100 and the most is 120000. |
| `pass_env` | Names of extra environment variables that the plugin may see. |

The name that sx uses for a plugin is the `name` from `hello`, in the form `namespace.name` (see [How sx talks to a plugin](#how-sx-talks-to-a-plugin)).
Content of the plugin shows as `namespace.name/item`.

sx uses only the capabilities that the plugin offers in `hello` and the user approved.
If a plugin offers a new capability later, sx ignores it until the user approves it.
sx also keeps the `name` that the plugin gave in `hello` when the user approved it.
A plugin that answers with another name is not used until the user runs `sx plugin enable` again.
A plugin that the user approved before sx kept the name has no saved name, and sx saves one at the next approval.

The content that goes to a server has a hash.
That content is the snippets, the profiles and the environments.
sx computes the hash from the names and the text. It never takes a hash from a plugin.
When the content changes, the hash differs from `approved_hash`.
The plugin then needs a new approval, and the old content stays in use until then.
A change to hosts or to their `tags` and `meta` does not need a new approval.

## The commands of the user

The user manages plugins with `sx plugin`:

| Command | What it does |
|---|---|
| `sx plugin add [--yes] [--name <name>] -- <command> [args]` | Starts the plugin and shows its name, its version, its capabilities and its snippets. When the user agrees, sx saves the plugin as on, under the name that the plugin gave. `--name` chooses another name. |
| `sx plugin add [--yes] [--name <name>] --url <url> [--token <token>]` | Starts a plugin that is a WebSocket server, shows what it offers, and saves it as on when the user agrees. `--token` gives the token that the server needs. |
| `sx plugin enable <name> [--yes]` | Starts a saved plugin that is off, shows what it offers and turns it on when the user agrees. Run it again to approve snippets that changed. |
| `sx plugin status [name]` | Starts the plugin and shows what it offers and which capabilities are approved. It shows the number of snippets, profiles and environments, the size of the snippets, and if they are the approved ones. It also shows the first lines of its stderr. |
| `sx plugin refresh` | Asks the plugins now, with `fresh` set, and shows what each one did to the host list. It also checks their snippets, profiles and environments and says if the content is not the approved content. |
| `sx plugin move <name> <first, last, up or down>` | Changes the place of the plugin in the chain. |
| `sx plugin list` | Shows the saved plugins and if they are on, or if their content changed at the last refresh. |
| `sx plugin disable <name>` | Turns the plugin off and forgets what the user approved. |
| `sx plugin remove <name>` | Deletes the saved plugin. |

`enable` and `status` ask for the snippets when the plugin offers them.
Use `status` while you write a plugin: it shows an error with the reason when the plugin fails,
and it shows what the plugin wrote on stderr.

On Windows, sx starts the program that the first word of `command` names.
A program that is a script with no `.exe` name, such as a shim, must be started through its interpreter.
Give the full path of the interpreter, and the script as an argument.

## Providing hosts

To work on the host list, offer `hosts` in `caps` and answer the `sync` request with `hosts`.
The user must approve `hosts` when they enable the plugin.
The user sees that the plugin can read and change the host list.

### The chain

sx first builds the list from every source: `~/.ssh/config` (`config`), `~/.ssh/known_hosts` (`known_hosts`), and the hosts that only the config of sx knows (`history`).
A `history` host is one that the user connected to, or saved options for.
Every host in the list has its `source`, so a plugin can tell them apart.
The `source` is for the plugin to read.
sx never reads it in the answer, because sx knows where each host came from.
A host from a plugin has priority over the history.
A host that the plugin adds, or a `history` host that the plugin sends back with other fields, is a host of that plugin, also after the user connects to it.
A plugin that sends a `history` host back as it got it leaves it in the history.
Then sx asks the plugins that are on, in the order that `sx plugin list` shows.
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
The plugins after it are not asked for hosts, but they are still asked for their content.
sx shows which plugin ended it in `sx plugin refresh` and on the Plugins page.

If a plugin fails (it does not start, it is too slow, it sends something that is not valid, or it answers with an error),
sx skips it, and the next plugin gets the list as it was.
The hosts that this plugin would have added or removed are not in the list for that run.

### Connecting

sx connects to a host that a plugin added as `ssh -o HostName=<hostname> -l <user> -p <port> -o ServerAliveInterval=<keepalive> <alias>`.
It leaves out the options that the plugin did not set.
For a host from `~/.ssh/config` that a plugin changed, sx gives ssh only the fields that changed.
The arguments that the user typed come first, so they win.
The keep-alive that the user saved for the host also wins over the `keepalive` of the plugin.
The `keepalive` of a plugin wins over the `keep_alive` default in `config.toml`.

sx leaves out an item when:

- the `alias` is empty, is longer than 255 characters, starts with `-`, or has a character other than letters, digits and `. _ - @ : % +`,
- the `hostname` or the `user` is not a safe word in the same way (a `hostname` may also have `[` and `]`),
- the `port` is `0`,
- the `keepalive` is more than 86400.

`tags` and `meta` follow the same rule as the other fields.
A list of tags that is not empty replaces the tags of the host, and a map that is not empty replaces its meta.
A host that the plugin sends with no tags keeps the tags it has.
sx sends the tags and the meta to the next plugin, with the rest of the host.
They never go to ssh.
The Hosts page shows the tags and the `key=value` facts of the selected host in one line.
sx adds no column for them: a plugin cannot change the layout of the Hosts page.

sx makes them short and plain.
It removes control characters and spaces at the ends, drops an empty tag, an empty key and a tag that comes twice, and cuts what is too long.
The limits are 20 tags of 32 characters, and 20 meta entries with a key of 32 characters and a value of 200 characters.
sx drops what is more than a limit, and the host stays.

### Setting the profile and the environment

A host can carry a `profile` and an `env`.
Each one must name a profile or an environment that exists: one of the user, or one that a plugin gave and the user approved.
A plugin profile or environment is named `<plugin>/<name>`.
sx ignores a name that it does not know, and the host keeps what it had.

**Do not set them unless you must.**
A value that a plugin sets is enforced.
It wins over the profile and the environment that the user chose for the host, and over the name patterns of an environment.
The Hosts page does not let the user change them for that host, and a `before_connect` hook gets the environment that the plugin set.
The user cannot tell why the choice does not work, and cannot turn it off except by disabling the plugin.
Leave both fields out, and the user keeps full control.
Set them only when the plugin must guarantee them, for example when a host must always show the badge of its environment.

The hook `before_connect` can set them too, for one connection.
The plugin then decides from what the hook sees, for example from the user.
A value of the hook wins over the value on the host entry, and a later plugin wins over an earlier one.

A plugin that gets a host with a `profile` or an `env` and leaves them out of its answer keeps the values.
Only a plugin that sets new values changes them.
They never go to ssh.

### Forcing snippets

A host can carry `snippets`: names of snippets that the host must get.
Use it when a host needs a snippet that the user's profile cannot know, for example a snippet that switches shell history off on a host that must not keep it.

- Only a snippet of the plugin itself counts, named `<plugin>/<name>`.
  The plugin must give the snippet in its `snippets` list, and the user must have approved it.
  sx leaves out any other name.
  A plugin that needs exact text must give its own snippet, and not rely on a file of the user.
- The forced snippets go after all the others, in the order the plugin gave.
  So they run last, and they can undo what an earlier snippet set up.
- The user cannot take them off.
  The Hosts page shows them as set, and it does not toggle them.
- A plugin only adds.
  A later plugin keeps the snippets of the plugins before it, and an answer with no `snippets` removes nothing.
- The hook `before_connect` can force snippets in the same way, with `snippets` in its answer.

The same advice as for the profile applies: force a snippet only when the host needs it.

### No saved list

sx keeps no copy of the host list.
It asks the plugins each time it needs the list: when the TUI starts, when the user connects to a host that a plugin gave, and for shell completion.
The TUI shows the hosts from `~/.ssh/config` and the history first, and then the list that the plugins made.
A plugin that is slow must keep its own cache, and skip it when `fresh` is `true`.

## Providing snippets

To give snippets, offer `snippets` in `caps` and answer the `sync` request with `snippets`.
The user must approve `snippets` when they enable the plugin.
sx shows the user each snippet with its size, and the hash of all the text.

The snippets are read-only for the user.
sx names them `<plugin>/<name>`, so a name never clashes with a file of the user.
They show on the Snippets page and on the Profiles page, and the user adds them to a profile or a host.
sx sends only the snippets that a profile or a host lists.
To change a snippet, the user copies it. The copy is a snippet of the user, and sx does not change it again.

sx keeps the approved snippets in `plugins/content.json` in its config directory.
It does not ask the plugin when it connects, and it does not write to `snippets/`.
The plugin is asked at `sx plugin enable`, and at every refresh: when the TUI starts, at `Ctrl-R` and at `sx plugin refresh`.
If it then gives other text, sx keeps the approved text and marks the plugin as changed.
The user reads the new text and approves it with `sx plugin enable`.
A plugin that fails at a refresh does not change anything.

The limits are:

- 500 snippets,
- 8 KiB of text for all the snippets of one plugin, because the text goes to the server in the start-up payload,
- a name that has the characters above, and appears once.

sx refuses the whole answer when one limit is broken.
When the user disables or removes the plugin, sx forgets the snippets.
A profile that lists a snippet that is gone sends nothing for it.

## Providing profiles

To give profiles, offer `profiles` in `caps` and answer the `sync` request with `profiles`.
The user must approve `profiles` when they enable the plugin.
sx shows each profile with its prompt and the number of snippets.
The profiles are part of the content hash, so a change to a profile needs a new approval.

sx names a profile `<plugin>/<name>`, and it is read-only.
The user picks it for a host, as they pick a profile of their own.
The approved profiles are kept with the snippets in `plugins/content.json`, and they are never written to `config.toml`.
When the plugin is disabled or removed, a host that used one of its profiles uses the default profile.

The limits are 100 profiles for one plugin and 200 snippet or theme names in one profile.
sx refuses the whole answer when a name is not valid or when a profile name appears twice.

## Providing environments

To give environments, offer `envs` in `caps` and answer the `sync` request with `envs`.
The user must approve `envs` when they enable the plugin.
sx shows each environment with its features, and the commands it guards.
The environments are part of the content hash, so a change to one needs a new approval.
This matters most for `guard`, because those patterns become shell code on the server, and for `confirm`.

sx names an environment `<plugin>/<name>`, and it is read-only.
The user tags a host with it, and sx suggests it for a host whose name matches a pattern.
The approved environments are kept with the other content in `plugins/content.json`, and they are never written to `config.toml`.
When the plugin is disabled or removed, a host that had one of its environments has no environment.

The limits are 100 environments for one plugin, 200 entries in one list, and 200 characters in one text.
sx refuses the whole answer when a name is not valid or appears twice, or when a limit is broken.

## Connection hooks

To take part in a connection, offer `hook.before_connect`, `hook.after_disconnect`, or both, in `caps`.
The user must approve them when they enable the plugin.
sx says what each one lets the plugin do.

A plugin gets one hook request for each connection, in a new run of the plugin, or in the process that already runs (see [Staying running](#staying-running)).
sx asks the plugins that offer `hook.before_connect` one after the other, in the order that `sx plugin list` shows.
The first one that answers `block` ends the run: sx does not start ssh, and it does not ask the plugins after it.
The `ssh_args` of the plugins that allowed add up.

A plugin that fails is not a `block`.
This covers a crash, a timeout, bad JSON, an error reply and a reply of another type.
sx shows a warning with the name of the plugin and goes on, so a broken plugin never keeps a user from a server.
Answer `block` on purpose when you want to refuse.

`before_connect` has 10 seconds, and `after_disconnect` has 3 seconds.
The user waits for the first one, so keep it quick.

### The ssh arguments of a hook

sx accepts these, and refuses the whole list when one is not allowed:

- `-o Key=Value` or `-oKey=Value` for any key except `ProxyCommand`, `LocalCommand`, `PermitLocalCommand`, `RemoteCommand`, `KnownHostsCommand`, `SetEnv`, `SendEnv` and `Include`.
- `-J`, `-L`, `-R`, `-D`, `-i`, `-p` and `-l`, each with a value.

The refused keys run a program on the machine of the user, or they belong to sx.
Any other argument is refused, and so is a value with a control character.

sx puts the arguments just before the host name.
ssh keeps the first value of an option, so an option that the user typed wins.

### What a hook sees

A hook sees the target host only: the name, the host name, the user, the port, the environment and the source.
The user is the one that was typed (`user@host`), or the one saved for the host, or the one in `~/.ssh/config`.
It never sees the other hosts, the ssh arguments of the user, the rc that sx sends, or the history.

## Staying running

A new process for each run costs the start-up time of the plugin.
A plugin that is slow to start can ask to stay running.
It offers the capability `session.persistent` in `caps`:

```json
{
  "v": 1,
  "id": 1,
  "type": "hello",
  "protocol": 1,
  "name": "acme.inventory",
  "version": "1.2.0",
  "caps": ["hosts", "session.persistent"],
  "transports": ["stdio"]
}
```

The user approves it as any other capability, and sx says that the plugin keeps running.
Without the approval, sx ignores the capability and ends the process after each run.

When the plugin stays running:

- sx starts the process once, says `hello`, and keeps the process.
  A later run sends only its requests, and no `hello`.
- The `id` of a request counts up in the same process.
  A reply must have the `id` of its request, so do not expect the numbers to start at a fixed value.
- The plugin reads requests until stdin closes, and then it exits.
  sx closes stdin when sx ends or when the user turns the plugin off.
  It kills a process that does not exit soon after.
- A request that gets no answer in its time ends the process, and the next request starts a new one.
  The same happens when the process ends between two requests.
  The plugin can be started again at any time, so it must keep nothing in memory that has to last.
- If two runs need the plugin at the same moment, for example a refresh and a hook, sx starts a second process for one of them.
  It keeps only one process for the plugin.

The process lives as long as sx runs.
In the TUI, one process serves the whole session.
For `sx <host>`, the hook before ssh and the hook after it use the same process, and it ends when sx ends.

## A plugin at a URL

A plugin can be a WebSocket server instead of a command.
sx starts nothing: the user, or a service manager, keeps the server running.
This suits a plugin that is slow to start, or one that serves many users.
The user adds it with `sx plugin add --url <url>`.

- Each message is one text frame, with the same JSON as a line on stdio.
  A frame that is not text is an error, and a message can have 4 MiB at most.
- sx connects for each run, says `hello`, sends the requests one by one, and closes the connection.
  Its `hello` says `"transports":["websocket"]`.
  The plugin has no stderr, so a plugin at a URL logs where it likes.
- `wss://` is checked with the certificates of the system.
  `ws://` is for this machine only: `localhost`, `127.0.0.1` and `::1`.
  sx refuses a URL with a user name or a password in it.
- The token comes from the form of the TUI, or from `--token`.
  The form saves the token in `config.toml` in a sealed form (AES-256-GCM, with a random key in `plugins/secret.key`).
  The key is on the same disk, so this keeps the token out of plain text and does not stop someone who can read both files.
  sx sends it as `Authorization: Bearer <token>` in the request that opens the connection.
  The token is never in the URL.
  A saved token that sx cannot open stops the run with a message.
- The user approves the `url`.
  A plugin whose `url` is not the approved one is not used until the user runs `sx plugin enable` again.
- `session.persistent` has no use at a URL, because the server already runs.
  The capabilities, the hooks, the limits and the times are the same as for a command.

The `websocket` examples are small servers that offer the same host and snippet as the other examples.
They listen on `127.0.0.1` and port 8765 (the variable `PORT` changes it).
If the variable `PLUGIN_TOKEN` is set, the server refuses a connection that does not send it as a bearer token.
Start the server, then add it:

```sh
sx plugin add --url ws://127.0.0.1:8765
```

With a token, start the server with `PLUGIN_TOKEN` set, and add the plugin with the same token, in the form or with `--token`.

## Versions and other transports

The message format has a version, and `v` is `1` today.
In `hello`, sx lists the versions it knows in `protocols`, and the plugin picks one.
If the plugin picks a version that sx does not know, sx stops the run.
A later version of sx can know more versions, and it can keep the old ones.

`transports` says how the messages travel.
sx knows `stdio`, which is stdin and stdout of a command, and `websocket`, which is text frames at a URL.
The user's config decides which one sx uses, and sx names it in its `hello`.
The messages do not depend on it, so a plugin uses the same messages over both.

## Encodings

The messages are JSON by default, and every example in this guide is JSON.
A plugin can choose MessagePack for the messages after `hello`, for example when its language has a fast MessagePack library or when it sends large host lists.
A plugin that wants JSON does nothing.

- `hello` and its answer are always JSON.
  In `hello`, sx lists the encodings that it knows in `encodings`: `json` and `msgpack`.
- The plugin names its choice in the field `encoding` of its answer to `hello`.
  Without the field, the encoding is `json`.
  A name that sx did not offer stops the run.

```json
{
  "v": 1,
  "id": 1,
  "type": "hello",
  "protocol": 1,
  "name": "acme.inventory",
  "version": "1.2.0",
  "caps": ["hosts"],
  "transports": ["stdio"],
  "encoding": "msgpack"
}
```

- A MessagePack message has the same fields and values as the JSON message, with `v`, `id` and `type`.
  Write each message as a map with the field names, and not as an array.
- On stdio, each MessagePack message has its length before it: 4 bytes, big endian, the number of bytes of the message.
  There is no newline.
  A message can have 4 MiB at most.
- In a WebSocket, a MessagePack message is one binary frame.
  A text frame after the plugin chose MessagePack is an error, and so is a binary frame when the encoding is JSON.
- A plugin that stays running keeps the encoding for all the later requests.

## The Node package

`sx-plugin-sdk` is an npm package for plugins written in Node.js or TypeScript.
Its source is in `sdk/node` in the repository.
It has the types of every message, and the code that runs a plugin, so you write only the logic.

The messages are JSON, and that needs nothing more.
To send them as MessagePack (see [Encodings](#encodings)), set `encoding: "msgpack"` and install one more package.
The SDK has no MessagePack code of its own.
Both packages below are optional peer dependencies, so a plugin that uses JSON installs neither.

- `@msgpack/msgpack`
  - Pros: it is written in TypeScript, it has builds for ES modules and for CommonJS, and it supports MessagePack extensions and timestamps.
  - Cons: it is bigger, about 900 KB on disk with both builds and the sources.
- `notepack.io`
  - Pros: it is small, about 90 KB on disk, and it describes itself as fast.
    This guide did not measure that.
  - Cons: it has a CommonJS build only. `import` still works, but a bundler or Node loads it as CommonJS.

Both have no dependencies, include their types, and work the same with the SDK.
The messages of sx need only maps, lists, text, numbers and booleans, so the extra features of `@msgpack/msgpack` are not needed.
Pick one by size and by what your project already uses.
The SDK uses `@msgpack/msgpack` first, and `notepack.io` when it is not installed.
To choose one yourself, pass the module: `runStdio(plugin, { msgpack })`.
`msgpackCodec` wraps either package, so the plugin code is the same, and it leaves out the fields that are `undefined`, as JSON does.
If sx does not offer `msgpack`, the messages stay JSON.

```ts
import { definePlugin, runStdio } from "sx-plugin-sdk";

const plugin = definePlugin({
  name: "acme.inventory",
  version: "1.0.0",
  provides: ["hosts"],
  async sync({ hosts, fresh }) {
    return {
      hosts: [...hosts, { alias: "cloud1", hostname: "10.1.2.3" }],
    };
  },
});

await runStdio(plugin);
```

- `definePlugin` checks the name and works out `caps`.
  `provides` says what `sync` gives: `hosts`, `snippets`, `profiles` or `envs`.
  A `beforeConnect` handler adds `hook.before_connect`, an `afterDisconnect` handler adds `hook.after_disconnect`, and `persistent: true` adds `session.persistent`.
- A handler that returns nothing leaves everything as it was.
  A `beforeConnect` that returns nothing allows the connection.
  A handler that throws gives an `error` reply, and the plugin keeps running.
  Throw a `PluginError` to choose the `code`.
- `runStdio` reads stdin and writes stdout, with the framing of the encoding, and it returns when stdin closes.
  It sends `console.log` to stderr, so a stray log line cannot break the messages.
- `serveWebSocket(plugin, { port, host, token })` runs the plugin as a server.
  It needs the package `ws`.
  With a `token`, it refuses a connection that does not send it as a bearer token.
- The field names are the ones on the wire, for example `ssh_args` and `exit_code`.
- `dispatch(plugin, request)` answers one request without a process, so a test can call a handler.

## Advice for authors

- **Keep stdout for messages.**
  Write logs to stderr, because sx never reads stderr as messages.
  Do not write to the terminal: the TUI owns it.
- **Never write a secret to stderr or to a snippet.**
  `sx plugin status` and the TUI show the first lines of stderr to the user.
  The text of a snippet goes to every server that uses it.
- **Make the content steady.**
  Any change to a snippet, a profile or an environment needs a new approval from the user.
  Do not put a date, a counter or a random value in them.
  Sort the lists, so the same data gives the same text.
- **Keep snippets small.**
  The text of all the snippets of one plugin is at most 8 KiB, and it goes to the server on each connection that uses them.
- **Answer fast.**
  The default time for a request is 5 seconds, and `before_connect` has 10 seconds.
  A plugin that needs a network call should keep its own cache, and answer from the cache when the call is slow.
- **Start fast, or stay running.**
  A hook starts the plugin for every connection.
  A plugin in a language that is slow to start should offer `session.persistent`, or leave the hooks out.
- **Stop when stdin closes.**
  A plugin that stays running must exit when it reads the end of stdin, so no process is left behind.
- **Answer every request type, and refuse what you do not know** with an `error` whose `code` is `unsupported`.
  Offer only the capabilities that you use: the user must approve each one.
- **Send back the hosts you got.**
  The answer to `hosts` is the whole list. A plugin that only adds a host must send the old hosts too.
- **Ask for the least.**
  A hook sees only the target host.
  Do not ask the user to approve a capability that your plugin does not need.
- **Set `version` in `hello`.**
  The user sees it when they approve the plugin.
- **Test with `sx plugin status`.**
  It shows an error with the reason and the first lines of stderr when the plugin fails.
