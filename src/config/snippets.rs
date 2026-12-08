//! Snippet files (`snippets/*`), what each kind of file means, and building the rc text that is
//! sent to the server from a profile's snippets, a host's extras and the prompt theme.

use super::*;

pub(super) fn snippets_dir(dir: &Path) -> PathBuf {
    dir.join("snippets")
}

/// What a snippet file is for, decided by its name: `.vim`, `.tmux`, `.inputrc` and `.prompt` files
/// are not shell code. `sx` wraps them into shell that uses them without writing a file on the
/// server (process substitution or a here-document). Everything else is plain shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnippetKind {
    Shell,
    Vim,
    Tmux,
    Inputrc,
    Prompt,
}

const KIND_SUFFIXES: &[(&str, SnippetKind)] = &[
    (".vim", SnippetKind::Vim),
    (".tmux", SnippetKind::Tmux),
    (".inputrc", SnippetKind::Inputrc),
    (".prompt", SnippetKind::Prompt),
];

pub fn snippet_kind(name: &str) -> SnippetKind {
    KIND_SUFFIXES.iter().find(|(s, _)| name.ends_with(s)).map_or(SnippetKind::Shell, |(_, k)| *k)
}

/// The name of a snippet without its kind suffix (`basics.vim` is `basics`).
fn bare_name(name: &str) -> &str {
    KIND_SUFFIXES.iter().find_map(|(s, _)| name.strip_suffix(s)).unwrap_or(name)
}

/// File name of a snippet: shell snippets get `.sh`, the other kinds keep the name as is.
pub fn snippet_file(name: &str) -> String {
    match snippet_kind(name) {
        SnippetKind::Shell => format!("{name}.sh"),
        _ => name.to_string(),
    }
}

/// True for a user-written prompt theme (`something.prompt`).
pub fn is_prompt_snippet(name: &str) -> bool {
    snippet_kind(name) == SnippetKind::Prompt
}

/// Names a profile or host can send (everything except prompt themes).
pub fn sendable(names: &[String]) -> Vec<String> {
    names.iter().filter(|n| !is_prompt_snippet(n)).cloned().collect()
}

/// Snippet names, sorted. Shell snippets are listed by file stem (`snippets/10-x.sh` is `10-x`),
/// the other kinds by full file name (`vimrc.vim`). Prefix names with numbers to order them.
pub fn list_snippets(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(snippets_dir(dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let file = path.file_name()?.to_str()?;
            match path.extension()?.to_str()? {
                "sh" => path.file_stem()?.to_str().map(String::from),
                _ if snippet_kind(file) != SnippetKind::Shell => Some(file.to_string()),
                _ => None,
            }
        })
        .collect();
    names.extend(crate::plugin::content::names(dir));
    names.sort();
    names
}

/// The plugin that a snippet comes from: its name is `<plugin>/<snippet>`. Such a snippet is
/// read-only.
pub fn snippet_plugin(name: &str) -> Option<&str> {
    name.split_once('/').map(|(plugin, _)| plugin)
}

pub fn read_snippet(dir: &Path, name: &str) -> io::Result<String> {
    if snippet_plugin(name).is_some() {
        return crate::plugin::content::read(dir, name).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the plugin snippet is not there"));
    }
    fs::read_to_string(snippets_dir(dir).join(snippet_file(name)))
}

/// The `version` of a preset, written `major.minor` in the front matter, such as `1.0`. A copy on disk
/// is older than the built-in one when its pair is smaller, so `1.2` is newer than `1.0` and `2.0` newer than `1.9`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}

impl Version {
    pub const fn new(major: u32, minor: u32) -> Version {
        Version { major, minor }
    }
}

impl std::str::FromStr for Version {
    type Err = ();

    /// Exactly two numbers with a dot between them: `1.0`, not `1` or `1.0.0`.
    fn from_str(s: &str) -> Result<Version, ()> {
        let (major, minor) = s.split_once('.').ok_or(())?;
        let number = |n: &str| if n.chars().all(|c| c.is_ascii_digit()) { n.parse().map_err(|_| ()) } else { Err(()) };
        Ok(Version { major: number(major)?, minor: number(minor)? })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// What a snippet says about itself, from the front matter at the top of the file:
///
/// ```text
/// ---
/// description: Colored ls and a few aliases
/// ---
/// ```
///
/// Only `description`, `version` (of the built-in presets) and `nerd-font` (of a `.prompt` snippet,
/// `yes` or `no`) are known so far, other keys are ignored. The front matter is never sent to the server. A file without it gets its `description` from a first line that is a comment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnippetMeta {
    pub description: Option<String>,
    /// The version of a built-in preset, so `sx init --presets` can tell an older copy.
    pub version: Option<Version>,
    /// Whether a `.prompt` snippet needs a Nerd Font. `None` leaves it to what the prompt draws.
    pub nerd_font: Option<bool>,
}

/// Splits the front matter off `text`. The front matter is a first line of `---`, `key: value`
/// lines, and a closing `---`. Without a closing line the text has none.
fn split_front_matter(text: &str) -> (Option<&str>, &str) {
    let rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = rest.strip_prefix("---\r\n").or_else(|| rest.strip_prefix("---\n")) else { return (None, text) };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (Some(&rest[..at]), &rest[at + line.len()..]);
        }
        at += line.len();
    }
    (None, text)
}

/// The text of a snippet without its front matter, which is what the server gets.
pub fn without_front_matter(text: &str) -> &str {
    split_front_matter(text).1
}

/// The comment character of a snippet's first line: `"` in vim files, `#` in the others.
fn comment_marker(name: &str) -> char {
    if snippet_kind(name) == SnippetKind::Vim { '"' } else { '#' }
}

/// Reads the front matter of `text`, or the first line when it is a comment.
pub fn parse_meta(name: &str, text: &str) -> SnippetMeta {
    let (front, _) = split_front_matter(text);
    if let Some(front) = front {
        let value = |wanted: &str| {
            front.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.trim() == wanted).then(|| unquote(value.trim()).to_string())
            })
        };
        return SnippetMeta {
            description: value("description").filter(|d| !d.is_empty()),
            version: value("version").and_then(|v| v.parse().ok()),
            nerd_font: value("nerd-font").and_then(|v| match v.to_ascii_lowercase().as_str() {
                "yes" | "true" => Some(true),
                "no" | "false" => Some(false),
                _ => None,
            }),
        };
    }
    let first = text.strip_prefix('\u{feff}').unwrap_or(text).lines().next().unwrap_or("").trim();
    let comment = first.strip_prefix(comment_marker(name)).filter(|c| !c.starts_with('!'));
    SnippetMeta { description: comment.map(|c| c.trim().to_string()).filter(|d| !d.is_empty()), version: None, nerd_font: None }
}

fn unquote(s: &str) -> &str {
    let quoted = |q: char| s.len() >= 2 && s.starts_with(q) && s.ends_with(q);
    if quoted('"') || quoted('\'') { &s[1..s.len() - 1] } else { s }
}

/// A snippet's front matter, or none when the file cannot be read.
pub fn snippet_meta(dir: &Path, name: &str) -> SnippetMeta {
    read_snippet(dir, name).map(|text| parse_meta(name, &text)).unwrap_or_default()
}

/// Like [`read_snippet`], without the front matter: the text that is sent to the server.
fn read_body(dir: &Path, name: &str) -> io::Result<String> {
    read_snippet(dir, name).map(|text| without_front_matter(&text).to_string())
}

pub fn write_snippet(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    if !is_valid_name(name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "use letters, digits, - _ . only"));
    }
    fs::create_dir_all(snippets_dir(dir))?;
    write_atomic(&snippets_dir(dir).join(snippet_file(name)), text.as_bytes())
}

pub fn delete_snippet(dir: &Path, name: &str) -> io::Result<()> {
    if snippet_plugin(name).is_some() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "a snippet of a plugin is read-only, copy it to change it"));
    }
    fs::remove_file(snippets_dir(dir).join(snippet_file(name)))
}

/// A here-document delimiter that does not occur on a line of its own in `text`.
fn heredoc_tag(base: &str, text: &str) -> String {
    let mut tag = format!("SX_EOF_{base}");
    while text.lines().any(|l| l == tag) {
        tag.push('_');
    }
    tag
}

/// Shell code that makes the server use `text` as a config file of the given kind.
pub(super) fn wrap_snippet(kind: SnippetKind, text: &str) -> String {
    let (base, func, cmds): (&str, &str, &[&str]) = match kind {
        SnippetKind::Vim => ("VIM", "__sx_vimrc", &["vim", "nvim"]),
        SnippetKind::Tmux => ("TMUX", "__sx_tmuxconf", &["tmux"]),
        SnippetKind::Inputrc => ("INPUTRC", "", &[]),
        SnippetKind::Shell | SnippetKind::Prompt => return text.to_string(),
    };
    let tag = heredoc_tag(base, text);
    let nl = if text.ends_with('\n') { "" } else { "\n" };
    if kind == SnippetKind::Inputrc {
        // Applied once, when the shell starts, one `bind` per line. `bind -f /dev/stdin` would read
        // nothing: readline sizes the file first, and bash 5.1 and newer give a here-document as a
        // pipe, whose size is 0. `bind` also takes the `$if` rules, one line at a time.
        return format!("while IFS= read -r __sx_l; do [ -n \"$__sx_l\" ] && bind \"$__sx_l\" 2>/dev/null; done <<'{tag}'\n{text}{nl}{tag}\nunset __sx_l\n");
    }
    let flag = if kind == SnippetKind::Tmux { "-f" } else { "-u" };
    let mut out = format!("{func}() {{ cat <<'{tag}'\n{text}{nl}{tag}\n}}\n");
    for cmd in cmds {
        out.push_str(&format!("{cmd}() {{ command {cmd} {flag} <({func}) \"$@\"; }}\n"));
    }
    out
}

/// The bash of a prompt theme: a built-in one, or a `.prompt` snippet of your own.
pub fn theme_text(dir: &Path, name: &str) -> Option<String> {
    if is_prompt_snippet(name) {
        read_body(dir, name).ok().map(|text| prompt::script_for(&text)).filter(|t| !t.is_empty())
    } else {
        prompt::theme(name).map(String::from)
    }
}

/// `clip` copies to the clipboard of the terminal you are sitting at, with the OSC 52 escape
/// sequence: `clip text`, or `cmd | clip` when something is piped in. It writes to `/dev/tty`, so
/// it still works at the end of a pipeline. The base64 is joined into one line because GNU
/// `base64` wraps at 76 columns.
const CLIP: &str = "clip() { case ${1-} in -h|--help) printf '%s\\n' 'usage: clip [text]' 'Copies text, or what is piped in, to the clipboard of the machine you sit at.' 'Example: cat file | clip'; return;; -*) echo \"clip: unknown option $1, see clip --help\" >&2; return 1;; esac; \
local d; if [ $# -gt 0 ]; then d=$(printf %s \"$*\" | base64); else d=$(base64); fi; \
printf '\\033]52;c;%s\\a' \"$(printf %s \"$d\" | tr -d '\\n')\" >/dev/tty; }\n";

/// `sx-sudo [user]` starts a shell for `user` (root by default) with your rc, like `sudo -i` but
/// with your prompt and aliases. `sudo` cleans the environment and the new shell reads only the
/// other user's own files, so the payload is sent again. It goes through the standard input of
/// `sudo`, not its arguments, because sudo writes its arguments in the server's log. The shell
/// takes the terminal back from its standard output, not from `/dev/tty`: `tty` then names the real
/// terminal, which `tmux` needs (its server cannot open the name `/dev/tty`).
const SUDO: &str = "sx-sudo() { case ${1-} in -h|--help) printf '%s\\n' 'usage: sx-sudo [user]' 'Starts a shell for [user] (root by default) with your prompt and aliases,' 'like sudo -i. It works only in a shell that sx started.'; return;; \
-*) echo \"sx-sudo: unknown option $1, see sx-sudo --help\" >&2; return 1;; esac; local u=${1:-root}; [ -n \"${__sx_payload-}\" ] || { echo 'sx-sudo: this shell was not started by sx' >&2; return 1; }; \
printf '%s\\n%s\\n' \"$__sx_payload\" \"${__sx_theme_cur-}\" | sudo -H -u \"$u\" bash -c 'read -r P; read -r T; export SX_RC=$P SX_THEME=$T; cd ~ 2>/dev/null; \
exec bash --rcfile <(printf %s \"$P\" | base64 -d | gunzip) -i <&1'; }\n";

/// `sx-zsh` starts zsh with your prompt, with nothing written on the server. zsh has no flag for an
/// rc file, it reads startup files only, so the prompt goes in the environment instead: the bash
/// `PS1` is translated by `__sx_zsh_ps1` and passed as `PS1`, which zsh takes from its environment.
/// `-f` skips every startup file, so nothing sets the prompt again, and `-o promptsubst` lets `$(...)`
/// in it run, as bash does. Aliases, functions and the server's own zsh setup are not there. What the
/// translation does not know is kept as plain text, and a `%` inside a `$(...)` is doubled by mistake.
/// The window title that `sx` puts in `PS1` is a `$(...)` that holds the text of `__sx_tc`, a bash
/// command that zsh would run wrongly, so it becomes the same title written as a zsh prompt escape.
const ZSH: &str = r#"__sx_zsh_ps1() {
  local s=$1 o= c n
  while [ -n "$s" ]; do
    if [ -n "${__sx_tc-}" ] && [[ $s == '$('"$__sx_tc"')'* ]]; then
      s=${s#'$('"$__sx_tc"')'}; o+=$'\e]0;[sx] '"${__sx_env_label:+$__sx_env_label }"$'%n@%m: %~\a'
      continue
    fi
    c=${s:0:1}; s=${s:1}
    case $c in
      '\')
        n=${s:0:1}; s=${s:1}
        case $n in
          u) o+='%n';; h) o+='%m';; H) o+='%M';; w) o+='%~';; W) o+='%1~';;
          '$') o+='%(!.#.$)';; '#') o+='%i';; '!') o+='%!';; j) o+='%j';; s) o+=zsh;;
          n) o+=$'\n';; r) o+=$'\r';; e) o+=$'\e';; a) o+=$'\a';; '\') o+='\';;
          t) o+='%D{%H:%M:%S}';; T) o+='%D{%I:%M:%S}';; A) o+='%D{%H:%M}';; '@') o+='%D{%I:%M %p}';;
          d) o+='%D{%a %b %d}';;
          '[') o+='%{';; ']') o+='%}';;
          D) if [[ $s == '{'*'}'* ]]; then o+="%D${s%%\}*}}"; s=${s#*\}}; fi;;
          *) o+=$n;;
        esac;;
      '%') o+='%%';;
      *) o+=$c;;
    esac
  done
  printf '%s' "$o"
}
sx-zsh() {
  case ${1-} in
    -h|--help)
      printf '%s\n' 'usage: sx-zsh' 'Starts zsh with your prompt, translated from bash, no aliases and it reads no startup files'
      return;;
    '') ;;
    *) echo "sx-zsh: unknown option $1, see sx-zsh --help" >&2; return 1;;
  esac
  command -v zsh >/dev/null || { echo 'sx-zsh: zsh is not installed on this server' >&2; return 1; }
  env PS1="$(__sx_zsh_ps1 "$PS1")" zsh -f -o promptsubst -i
}
"#;

/// `sx-tmux [arguments]` runs tmux so that every window it opens starts with your rc, like the shell
/// `sx` started: your prompt, aliases and the `sx-*` commands. A pane is a new bash that reads only
/// the server's own files, so the config tells tmux to start it with the payload. The payload
/// reaches the tmux server in `SX_RC`. Your tmux config is loaded as usual (or your tmux snippet
/// when you have one, as the `tmux` wrapper does), and a `default-command` you set yourself wins.
/// Only a tmux server that `sx-tmux` starts is changed: an already running one keeps its own.
const TMUX: &str = r#"__sx_tmux_conf() {
  local f
  cat <<'EOT'
set -g default-command 'bash -c "[ -n \"\$SX_RC\" ] && exec bash --rcfile <(printf %s \"\$SX_RC\" | base64 -d | gunzip) -i; exec \"\$SHELL\" -l"'
EOT
  if declare -F __sx_tmuxconf >/dev/null; then
    __sx_tmuxconf
  else
    echo 'source-file -q /etc/tmux.conf'
    for f in ~/.tmux.conf "${XDG_CONFIG_HOME:-$HOME/.config}/tmux/tmux.conf"; do
      [ -f "$f" ] && { printf 'source-file -q "%s"\n' "$f"; break; }
    done
  fi
}
sx-tmux() {
  case ${1-} in
    -h|--help)
      printf '%s\n' 'usage: sx-tmux [tmux arguments]' \
        'Runs tmux so that every window has your prompt, aliases and sx-* commands.' \
        'It takes the same arguments as tmux, and starts or attaches a session when there are none.' \
        'A tmux server that is already running keeps its own shells.'
      return;;
  esac
  [ -n "${__sx_payload-}" ] || { echo 'sx-tmux: this shell was not started by sx' >&2; return 1; }
  SX_RC=$__sx_payload command tmux -f <(__sx_tmux_conf) "$@"
}
"#;

/// The shell that `sx-sudo` starts gets the theme you chose with `sx-theme` in `SX_THEME`, and the
/// rc applies it last, since the payload only holds the theme of the profile. Without `sx-theme`
/// there is nothing to apply, and a name the rc does not know is ignored.
const RESTORE_THEME: &str = "__sx_t0=${SX_THEME-}; unset SX_THEME\n\
[ -n \"$__sx_t0\" ] && command -v sx-theme >/dev/null && sx-theme \"$__sx_t0\" 2>/dev/null; unset __sx_t0\n";

/// The server side of terminal integration, built from the profile's two switches: the window
/// title (`title`) and the prompt marks (`marks`). The badge of an environment goes in the prompt
/// whatever the switches say.
///
/// The job count is always there, and has no switch. `__sx_title` counts the running and the stopped
/// jobs of the shell before each prompt and sets `__sx_jobs` to a yellow `↓N` with a space after it,
/// or to nothing when there are none.
/// `${__sx_jobs}` goes in `PS1` with the badge, right before the prompt symbol. It is a variable and
/// not a function, so a shell that did not inherit it (`sudo -i`) shows nothing. The color uses
/// `\001` and `\002`, the marks that readline reads as "no width", since bash does not turn `\[`
/// into them inside the value of a variable.
///
/// The title: the terminal's window and tab title (OSC 0) is set to `[sx] user@host: dir` at every
/// prompt, so it follows `cd` and a different connection. The code in `__sx_tc` prints the sequence.
/// It is added to the end of `PS1`, inside `\[ \]` so it has no width, because bash prints `PS1`
/// after `PROMPT_COMMAND` and a server's own `PS1` usually sets a title of its own, which would win
/// from anywhere earlier. The code sits inside `PS1` as a command substitution, not in a function,
/// so it also runs in a shell that did not inherit one, such as the one `sudo -i` starts.
///
/// A host tagged with an environment (see `envs/mod.rs`) also gets `__sx_env_label` in the title, and
/// `__sx_env_badge`, a colored label, in the prompt right before its `$` or `#` (see `BADGE_FUNCTION`).
///
/// The marks: the same hooks mark the prompt for the terminal (OSC 133, "semantic prompt"): `A` starts the
/// prompt, at the front of `PS1`, `B` ends it, after the title, `C` starts the command's output
/// (`PS0`, bash 4.4 or newer), and `D;status` ends the command, sent before the next prompt except
/// the first. A terminal that knows them can jump between prompts, select one command's output and
/// mark failed commands. `__sx_ps1` adds the marks to `PS1`, once, also after `sx-theme` replaced it.
/// `__sx_title` (in `PROMPT_COMMAND`) sends `D`, calls `__sx_ps1`, and returns the status it got so
/// `$?` is intact.
fn terminal_block(title: bool, marks: bool) -> String {
    let mut out = String::new();
    if title {
        out.push_str(TITLE_COMMAND);
    }
    // The front of PS1: the A mark, with the badge after it. Each piece is added once, so the
    // hook can run before every prompt and also after `sx-theme` replaced PS1.
    let mut front = String::new();
    if marks {
        front.push_str(r#"case $PS1 in *'133;A'*) ;; *) PS1='\[\e]133;A\a\]'$PS1;; esac; "#);
    }
    out.push_str("__sx_env_badge=$__sx_env_badge'${__sx_jobs}'\n");
    out.push_str(BADGE_FUNCTION);
    front.push_str("__sx_badge; ");
    // The end of PS1: the title, then the B mark.
    let mut back = String::new();
    if title {
        back.push_str(r"\[\$($__sx_tc)\]");
    }
    if marks {
        back.push_str(r"\[\e]133;B\a\]");
    }
    let seen = if marks { "133;B" } else { "__sx_tc" };
    let tail = if back.is_empty() {
        String::new()
    } else {
        format!(r#"case $PS1 in *'{seen}'*) ;; *) PS1="$PS1{back}";; esac; "#)
    };
    out.push_str(&format!("__sx_ps1() {{ {front}{tail}}}\n"));
    let d_mark = if marks { r#"[ -n "$__sx_seen" ] && printf '\033]133;D;%s\a' "$s"; "# } else { "" };
    out.push_str(&format!("__sx_title() {{ local s=$?; {d_mark}{JOBS_COUNT}__sx_seen=1; __sx_ps1; return $s; }}\n"));
    if marks {
        out.push_str(r"case ${PS0-} in *'133;C'*) ;; *) PS0=${PS0-}'\e]133;C\a';; esac");
        out.push('\n');
    }
    out.push_str(r#"case $PROMPT_COMMAND in *__sx_title*) ;; *) PROMPT_COMMAND="__sx_title${PROMPT_COMMAND:+;$PROMPT_COMMAND}";; esac"#);
    out.push('\n');
    out
}

/// Defines `__sx_badge`, which puts the badge in `PS1`, once, right before the prompt symbol: the last
/// `\$`, or a `$` or `#` that ends the prompt. A badge in front of a prompt of several lines would push
/// its first line to the right and break the alignment of the lines drawn under it (`╭─` over `╰─`),
/// and the symbol is on the line you type on. Color codes right before the symbol stay with it. A
/// space goes before the badge when the text before it ends in a letter, a digit or a closing bracket
/// (`~/src [PROD] $`), not after a drawing character (`╰─[PROD] $`) and not at the start of a line
/// (`\n`). A prompt with no symbol gets
/// the badge at the front.
pub(super) const BADGE_FUNCTION: &str = r#"__sx_badge() {
  case $PS1 in *"$__sx_env_badge"*) return;; esac
  local h=${PS1%\\\$*} t
  if [ "$h" = "$PS1" ]; then
    t=${PS1%"${PS1##*[![:space:]]}"}
    case $t in *'$'|*'#') h=${t%?};; *) PS1=$__sx_env_badge$PS1; return;; esac
  fi
  while :; do
    case $h in *'\]') t=${h%\\\[*}; [ "$t" = "$h" ] && break; h=$t;; *) break;; esac
  done
  t=; [[ $h == *[[:alnum:]\]\)~/] && $h != *'\n' ]] && t=' '
  PS1=$h$t$__sx_env_badge${PS1:${#h}}
}
"#;

/// The part of `__sx_title` that sets `__sx_jobs`, see [`terminal_block`].
const JOBS_COUNT: &str = r#"set -- $(jobs -rp) $(jobs -sp); __sx_jobs=; [ $# -gt 0 ] && __sx_jobs=$'\001\e[33m\002'"↓$# "$'\001\e[0m\002'; "#;

/// Sets `__sx_tc`, the command that prints the window title: `[sx] user@host: dir`, with the
/// environment's label before the user when the host has one.
const TITLE_COMMAND: &str = r##"__sx_tc='d=$PWD;case $d in "$HOME"*) d="~${d#"$HOME"}";; esac;printf "\033]0;[sx] %s%s@%s: %s\a" "${__sx_env_label:+$__sx_env_label }" "${USER:-$(id -un)}" "${HOSTNAME%%.*}" "$d"'
"##;

/// Bash that defines `sx-theme`, which switches the prompt in a running session. `sx-theme` lists
/// previews them, `sx-theme -l` lists the names and `sx-theme <name>` applies one. `sxt` is an
/// alias for it. It holds the profile's own theme and the ones the profile lists (`wanted`),
/// built-in or a `.prompt` snippet, since the rc is sent once and the server has nothing to fetch
/// them from later. `None` when there is no theme at all.
fn theme_switcher(dir: &Path, wanted: &[String], current: Option<&str>) -> Option<String> {
    let mut names: Vec<String> = prompt::THEMES.iter().map(|(n, _)| n.to_string()).collect();
    names.extend(list_snippets(dir).into_iter().filter(|n| is_prompt_snippet(n)));
    names.retain(|n| !n.contains(['\'', ' ']) && (wanted.contains(n) || current == Some(n.as_str())));
    names.sort_by_key(|n| n.to_lowercase());
    if names.is_empty() {
        return None;
    }
    let mut out = String::from("__sx_theme_text() { case $1 in\n");
    let mut listed = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let Some(text) = theme_text(dir, name) else { continue };
        let tag = heredoc_tag(&format!("THEME{i}"), &text);
        let nl = if text.ends_with('\n') { "" } else { "\n" };
        out.push_str(&format!("'{name}') cat <<'{tag}'\n{text}{nl}{tag}\n;;\n"));
        listed.push(name.as_str());
    }
    out.push_str("*) return 1;; esac; }\n");
    out.push_str(&SWITCHER.replace("@LIST@", &listed.join(" ")).replace("@GIT@", prompt::GIT).replace("@RC@", prompt::RC));
    Some(out)
}

/// The commands around the theme texts. `sx-theme` alone previews every theme: each one is run in a
/// subshell and its `PS1` is expanded with `${PS1@P}` (bash 4.4 or newer), so the preview shows the
/// real host, directory and git branch. Older bash gets the names only. The `\001` and `\002` that
/// `\[` and `\]` leave in the expanded text are removed, and so is the CR: an interactive bash
/// expands the `\n` of a prompt to CR LF, and a CR inside a box would send the cursor back to the
/// first column.
const SWITCHER: &str = r#"__sx_strip() { local s=$1 o=; while [[ $s == *$'\e['* ]]; do o+=${s%%$'\e['*}; s=${s#*$'\e['}; s=${s#*m}; done; REPLY=$o$s; }
__sx_theme_show() {
  local n p l r i j k cols iw c d row nw=0 mw=0 H=1 G='@GIT@' R='@RC@'
  local -a names=() lines=()
  local dim=$'\e[90m' off=$'\e[0m'
  if ! (( BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 404 )) || [[ ${LC_ALL:-${LC_CTYPE:-$LANG}} != *[Uu][Tt][Ff]*8* ]]; then
    echo '@LIST@'; return
  fi
  for n in @LIST@; do
    p=$( cd ~ 2>/dev/null; eval "$(__sx_theme_text "$n")"; PS1=${PS1//"$G"/ (main)}; PS1=${PS1//"$R"/ ✗1}; PS1=${PS1//\\u/you}; PS1=${PS1//\\[hH]/server}; PS1=${PS1//\\w/'~/app'}; PS1=${PS1//\\W/app}; printf %s "${PS1@P}" )
    p=${p//[$'\001\002\r']/}
    names+=("$n"); k=$(( ${#names[@]} - 1 )); (( ${#n} > nw )) && nw=${#n}
    r=0
    while (( r < 4 )) && IFS= read -r l; do
      lines[k * 4 + r]=$l; __sx_strip "$l"; (( ${#REPLY} > mw )) && mw=${#REPLY}
      (( ++r > H )) && H=$r
    done <<<"$p"
  done
  iw=$(( mw + 2 )); (( nw + 3 > iw )) && iw=$(( nw + 3 ))
  cols=${COLUMNS:-$(tput cols 2>/dev/null)}; cols=$(( (${cols:-80} + 2) / (iw + 4) ))
  (( cols < 1 )) && cols=1; (( cols > ${#names[@]} )) && cols=${#names[@]}
  for (( i = 0; i < ${#names[@]}; i += cols )); do
    for (( r = -1; r <= H; r++ )); do
      row=
      for (( j = i; j < i + cols && j < ${#names[@]}; j++ )); do
        n=${names[j]}
        if (( r < 0 )); then
          printf -v d '%*s' $(( iw - ${#n} - 3 )) ''; c="${dim}┌─ ${off}"$'\e[1m'"${n}${off}${dim} ${d// /─}┐"
        elif (( r == H )); then
          printf -v d '%*s' "$iw" ''; c="${dim}└${d// /─}┘"
        else
          l=${lines[j * 4 + r]}; __sx_strip "$l"; printf -v d '%*s' $(( iw - 2 - ${#REPLY} )) ''; c="${dim}│${off} ${l}${off}${d} ${dim}│"
        fi
        row+=${row:+  }$c$off
      done
      printf '%s\n' "$row"
    done
  done
  printf '%sApply one with: sx-theme <name>%s\n' "$dim" "$off"
}
sx-theme() {
  case $1 in
    '') __sx_theme_show; return;;
    -l|--list) echo '@LIST@'; return;;
    -h|--help)
      printf '%s\n' 'usage: sx-theme [name]' '       sx-theme -l | --list' '       sx-theme -h | --help' \
        'Changes the prompt of this shell.' \
        '  (no name)    preview every theme' \
        '  <name>       use the theme <name>' \
        '  -l, --list   list the theme names' \
        'sxt is the same command.'
      return;;
    -*) echo "sx-theme: unknown option $1, see sx-theme --help" >&2; return 1;;
  esac
  local t
  t=$(__sx_theme_text "$1") || { echo "sx-theme: no theme named $1" >&2; return 1; }
  eval "$t"; __sx_ps1; __sx_theme_cur=$1
}
alias sxt=sx-theme
complete -W '@LIST@' sx-theme sxt
"#;

/// The PS1 string of a prompt theme, for the preview.
pub fn theme_ps1(dir: &Path, name: &str) -> Option<String> {
    if is_prompt_snippet(name) {
        read_body(dir, name).ok().and_then(|text| prompt::file_ps1(&text))
    } else {
        prompt::theme(name).and_then(prompt::extract_ps1)
    }
}

/// `sx-info` shows what `sx` gave this shell. The values that only the build knows (version, profile,
/// prompt, snippet names) are set as plain variables in front of the function.
const INFO: &str = r#"sx-info() {
  case ${1-} in
    -h|--help)
      printf '%s\n' 'usage: sx-info' 'Shows the sx version, the server, the environment and its guarded commands,' 'what sx gave this shell (profile, prompt, snippets), the bash version and the payload size.'
      return;;
    '') ;;
    *) echo "sx-info: unknown option $1, see sx-info --help" >&2; return 1;;
  esac
  [ -n "${__sx_payload-}" ] || { echo 'sx-info: this shell was not started by sx' >&2; return 1; }
  local theme=${__sx_theme_cur:-$__sx_i_prompt}
  # the sx version, where you are, then what sx gave you, then bash and the size
  set -- "sx version" "$__sx_i_ver" server "${HOSTNAME:-$(hostname)}"
  [ -z "${__sx_env_label-}" ] || set -- "$@" environment "$__sx_env_label"
  if [ "${#__sx_guard_patterns[@]}" -gt 0 ]; then
    local g; printf -v g '%s, ' "${__sx_guard_patterns[@]}"; set -- "$@" "guarded commands" "${g%, }"
  fi
  set -- "$@" profile "$__sx_i_profile" prompt "${theme:-none}" "shell snippets" "${__sx_i_shell:-none}"
  [ -z "$__sx_i_inputrc" ] || set -- "$@" "inputrc snippets" "$__sx_i_inputrc"
  [ -z "$__sx_i_vim" ] || set -- "$@" "vim snippets" "$__sx_i_vim"
  [ -z "$__sx_i_tmux" ] || set -- "$@" "tmux snippets" "$__sx_i_tmux"
  set -- "$@" bash "${BASH_VERSION%%[!0-9.]*}" "payload size" "${#__sx_payload} bytes, compressed"
  # colors only on a terminal, and not when NO_COLOR is set
  local b= r= c=
  if [ -t 1 ] && [ -z "${NO_COLOR-}" ]; then b=$'\e[36m' r=$'\e[0m'; fi
  while [ $# -gt 1 ]; do
    c=; [ -z "$b" ] || case $1 in "sx version"|environment) c=$'\e[1m';; "guarded commands") c=$'\e[33m';; esac
    printf '%s%-17s%s %s%s%s\n' "$b" "$1" "$r" "$c" "$2" "${c:+$r}"
    shift 2
  done
}
"#;

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The names of the snippets sent, by kind, for `sx-info`.
pub(super) struct SentSnippets<'a> {
    pub(super) shell: &'a [String],
    pub(super) inputrc: &'a [String],
    pub(super) vim: &'a [String],
    pub(super) tmux: &'a [String],
}

/// The snippet names for `sx-info`. The line says the kind, so the suffix is left out.
fn bare_names(names: &[String]) -> String {
    names.iter().map(|n| bare_name(n)).collect::<Vec<_>>().join(", ")
}

pub(super) fn info_block(profile: &str, prompt: Option<&str>, sent: &SentSnippets) -> String {
    format!(
        "__sx_i_ver={}\n__sx_i_profile={}\n__sx_i_prompt={}\n__sx_i_shell={}\n__sx_i_inputrc={}\n__sx_i_vim={}\n__sx_i_tmux={}\n{INFO}",
        sh_quote(env!("CARGO_PKG_VERSION")),
        sh_quote(profile),
        sh_quote(prompt.unwrap_or("")),
        sh_quote(&bare_names(sent.shell)),
        sh_quote(&bare_names(sent.inputrc)),
        sh_quote(&bare_names(sent.vim)),
        sh_quote(&bare_names(sent.tmux)),
    )
}

/// Builds the rc text sent to the server: the profile's snippets (sorted by name), then its prompt
/// theme. The theme comes last so an explicit choice wins over any `PS1` set in a snippet.
pub fn build_rc(dir: &Path, cfg: &Config, profile: &str) -> String {
    build_rc_with(dir, cfg, profile, HostSnippets::default(), None, false)
}

/// Like [`build_rc`], plus the extra snippets set for one host.
/// `truecolor` is whether the local terminal shows 24-bit colors, for the badge of the environment.
pub fn build_rc_for_host(dir: &Path, cfg: &Config, profile: &str, host: &str, truecolor: bool) -> String {
    let own = HostSnippets { extra: cfg.host_snippets(host), without: cfg.host_without(host), forced: cfg.host_forced(host) };
    build_rc_with(dir, cfg, profile, own, cfg.env_of(host), truecolor)
}

fn push_block(out: &mut String, title: &str, body: &str) {
    out.push_str(&format!("# --- {title} ---\n{body}"));
    if !body.ends_with('\n') {
        out.push('\n');
    }
}

/// The snippets that one host changes in its profile.
#[derive(Default, Clone, Copy)]
struct HostSnippets<'a> {
    /// Added to the ones of the profile.
    extra: &'a [String],
    /// Taken off from the ones of the profile.
    without: &'a [String],
    /// Forced by a plugin. They go last, and `without` cannot take them off.
    forced: &'a [String],
}

fn build_rc_with(
    dir: &Path,
    cfg: &Config,
    profile: &str,
    host: HostSnippets,
    env: Option<(&str, &super::Env)>,
    truecolor: bool,
) -> String {
    let Some(p) = cfg.profile(profile) else { return String::new() };
    let HostSnippets { extra, without, forced } = host;
    let mut out = String::new();
    let wanted = |n: &String| !forced.contains(n) && ((p.snippets.contains(n) && !without.contains(n)) || extra.contains(n));
    // Every vim snippet is joined into one config, and every tmux snippet into one, because the
    // server runs the program with a single file. They go after the shell snippets.
    let mut merged: Vec<(SnippetKind, Vec<String>, String)> = Vec::new();
    let (mut shell, mut inputrc): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    // A snippet that a plugin forces goes after the others, in the order the plugin gave, and `without` cannot remove it.
    let all = list_snippets(dir);
    let last = forced.iter().filter(|n| all.contains(n));
    let ordered: Vec<String> = all.iter().filter(|n| wanted(n)).chain(last).cloned().collect();
    for name in ordered.into_iter().filter(|n| !is_prompt_snippet(n)) {
        let Ok(text) = read_body(dir, &name) else { continue };
        let kind = snippet_kind(&name);
        if matches!(kind, SnippetKind::Vim | SnippetKind::Tmux) {
            match merged.iter_mut().find(|m| m.0 == kind) {
                Some(m) => {
                    m.1.push(name);
                    if !m.2.ends_with('\n') {
                        m.2.push('\n');
                    }
                    m.2.push_str(&text);
                }
                None => merged.push((kind, vec![name], text)),
            }
            continue;
        }
        push_block(&mut out, &name, &wrap_snippet(kind, &text));
        if kind == SnippetKind::Inputrc { inputrc.push(name) } else { shell.push(name) }
    }
    for (kind, names, text) in &merged {
        push_block(&mut out, &names.join(", "), &wrap_snippet(*kind, text));
    }
    push_block(&mut out, "clip", CLIP);
    push_block(&mut out, "sx-sudo", SUDO);
    push_block(&mut out, "sx-tmux", TMUX);
    push_block(&mut out, "sx-zsh", ZSH);
    let names_of = |k: SnippetKind| merged.iter().filter(|m| m.0 == k).flat_map(|m| m.1.clone()).collect::<Vec<_>>();
    let (vim, tmux) = (names_of(SnippetKind::Vim), names_of(SnippetKind::Tmux));
    push_block(&mut out, "sx-info", &info_block(profile, p.prompt.as_deref(), &SentSnippets { shell: &shell, inputrc: &inputrc, vim: &vim, tmux: &tmux }));
    if let Some(name) = p.prompt.as_deref()
        && let Some(text) = theme_text(dir, name)
    {
        out.push_str(&format!("# --- prompt: {name} ---\n{text}"));
        if !text.ends_with('\n') {
            out.push('\n');
        }
    }
    if let Some(switcher) = theme_switcher(dir, &p.themes, p.prompt.as_deref()) {
        out.push_str("# --- sx-theme ---\n");
        out.push_str(&switcher);
    }
    let terminal = terminal_block(p.title, p.marks);
    push_block(&mut out, "title", &format!("{}{terminal}", super::env_shell_vars(env, truecolor)));
    if let Some(guard) = env.map(|(_, e)| e.shell_guard()).filter(|g| !g.is_empty()) {
        push_block(&mut out, "guard", &guard);
    }
    if out.contains("# --- sx-theme ---") {
        push_block(&mut out, "theme from sx-sudo", RESTORE_THEME);
    }
    out
}
