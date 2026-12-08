use super::*;
use crate::tests::testutil::bash_at_least;

fn setup() -> (tempfile::TempDir, Config) {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, created) = ensure_initialized(tmp.path()).unwrap();
    assert!(created);
    (tmp, cfg)
}

#[test]
fn first_run_creates_samples_and_default_profile() {
    let (tmp, cfg) = setup();
    assert_eq!(list_snippets(tmp.path()), ["20-aliases", "cmd-colors", "colorterm", "completion-colors.inputrc", "dir-keys", "history-search.inputrc", "keys-fix.inputrc", "man-colors", "menu-complete.inputrc", "no-bell.inputrc", "no-history", "sudo-esc.inputrc", "utf8", "vim-basic.vim", "vim-dark.vim", "vim-indent-2.vim", "vim-indent-4.vim", "vim-indent-tabs.vim", "vim-keys.vim", "vim-mouse.vim", "vim-no-traces.vim", "vim-recommended.vim"]);
    assert_eq!(cfg.profiles["default"].snippets, ["20-aliases"]);
    assert_eq!(cfg.profiles["default"].prompt.as_deref(), Some(prompt::DEFAULT_THEME));
    assert!(!ensure_initialized(tmp.path()).unwrap().1);
}

#[test]
fn default_theme_exists() {
    assert!(prompt::theme(prompt::DEFAULT_THEME).is_some());
}

#[test]
fn build_rc_orders_by_name_and_skips_unselected() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "05-first", "echo first").unwrap();
    write_snippet(tmp.path(), "30-last", "echo last").unwrap();
    cfg.toggle_snippet("default", "05-first");
    cfg.toggle_snippet("default", "30-last");
    cfg.toggle_snippet("default", "20-aliases"); // off
    cfg.set_prompt("default", None);
    let rc = build_rc(tmp.path(), &cfg, "default");
    let (snippets, clip) = rc.split_once("# --- clip ---\n").unwrap();
    assert_eq!(snippets, "# --- 05-first ---\necho first\n# --- 30-last ---\necho last\n");
    assert!(clip.starts_with("clip() {"), "{clip}");
    assert!(clip.contains("# --- title ---\n__sx_env_badge=''\n__sx_env_label=''\n__sx_tc='"), "{clip}");
}

#[test]
fn prompt_theme_is_appended_after_snippets() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "99-mine", "export PS1='mine> '").unwrap();
    cfg.toggle_snippet("default", "99-mine");
    cfg.set_prompt("default", Some("minimal"));
    let rc = build_rc(tmp.path(), &cfg, "default");
    let theme = prompt::theme("minimal").unwrap();
    let rc = rc.split("# --- sx-theme ---").next().unwrap();
    assert!(rc.ends_with(&format!("# --- prompt: minimal ---\n{theme}")), "{rc}");
    assert!(rc.find("mine> ").unwrap() < rc.find("# --- prompt: minimal").unwrap());
}

#[test]
fn no_theme_means_no_ps1_and_unknown_theme_is_ignored() {
    let (tmp, mut cfg) = setup();
    cfg.set_prompt("default", None);
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("export PS1"));
    cfg.set_prompt("default", Some("no-such-theme"));
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("export PS1"));
}

#[test]
fn snippet_kinds_follow_the_name() {
    assert_eq!(snippet_kind("20-aliases"), SnippetKind::Shell);
    assert_eq!(snippet_kind("vimrc.vim"), SnippetKind::Vim);
    assert_eq!(snippet_kind("t.tmux"), SnippetKind::Tmux);
    assert_eq!(snippet_kind("r.inputrc"), SnippetKind::Inputrc);
    assert_eq!(snippet_kind("mine.prompt"), SnippetKind::Prompt);
    assert_eq!(snippet_kind("vim"), SnippetKind::Shell);
}

#[test]
fn non_shell_snippets_are_listed_by_full_name_and_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    write_snippet(tmp.path(), "20-aliases", "alias x=y\n").unwrap();
    write_snippet(tmp.path(), "vimrc.vim", "set number\n").unwrap();
    write_snippet(tmp.path(), "mine.prompt", "export PS1='x> '\n").unwrap();
    assert_eq!(list_snippets(tmp.path()), ["20-aliases", "mine.prompt", "vimrc.vim"]);
    assert_eq!(read_snippet(tmp.path(), "vimrc.vim").unwrap(), "set number\n");
    assert!(tmp.path().join("snippets").join("vimrc.vim").exists());
    delete_snippet(tmp.path(), "vimrc.vim").unwrap();
    assert_eq!(list_snippets(tmp.path()), ["20-aliases", "mine.prompt"]);
    assert_eq!(sendable(&list_snippets(tmp.path())), ["20-aliases"]);
}

#[test]
fn vim_tmux_and_inputrc_snippets_become_shell_without_writing_files() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "vimrc.vim", "set number").unwrap();
    write_snippet(tmp.path(), "t.tmux", "set -g mouse on\n").unwrap();
    write_snippet(tmp.path(), "r.inputrc", "set bell-style none\n").unwrap();
    for n in ["vimrc.vim", "t.tmux", "r.inputrc"] {
        cfg.toggle_snippet("default", n);
    }
    cfg.set_prompt("default", None);
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("__sx_vimrc() { cat <<'SX_EOF_VIM'\nset number\nSX_EOF_VIM\n}\n"), "{rc}");
    assert!(rc.contains("vim() { command vim -u <(__sx_vimrc) \"$@\"; }"), "{rc}");
    assert!(rc.contains("nvim() { command nvim -u <(__sx_vimrc) \"$@\"; }"), "{rc}");
    assert!(rc.contains("tmux() { command tmux -f <(__sx_tmuxconf) \"$@\"; }"), "{rc}");
    assert!(rc.contains("bind \"$__sx_l\" 2>/dev/null; done <<'SX_EOF_INPUTRC'\nset bell-style none\nSX_EOF_INPUTRC\nunset __sx_l\n"), "{rc}");
}

#[test]
fn heredoc_tag_never_collides_with_the_content() {
    let text = "a\nSX_EOF_VIM\nb\n";
    let wrapped = wrap_snippet(SnippetKind::Vim, text);
    assert!(wrapped.contains("<<'SX_EOF_VIM_'"), "{wrapped}");
    assert!(wrapped.contains("\nSX_EOF_VIM_\n}"), "{wrapped}");
}

#[test]
fn generated_shell_actually_works_in_bash() {
    // Runs only where bash exists (Linux, macOS, Git Bash); proves the wrapper parses and the
    // functions hand the config over through the process substitution.
    if !bash_at_least(3, 0) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.profiles.insert("p".into(), Profile { snippets: vec!["v.vim".into()], ..Profile::default() });
    write_snippet(tmp.path(), "v.vim", "set number\nset tw=80\n").unwrap();
    let rc = build_rc(tmp.path(), &cfg, "p");
    // Stand in for the real editor: `command vim -u FILE` prints FILE.
    let script = format!("command() {{ shift; [ \"$1\" = -u ] && cat \"$2\"; }}\n{rc}\nvim");
    // The script goes in on stdin: quoting a multi-line script as an argument is not reliable
    // when `bash` is a launcher such as WSL's bash.exe.
    use std::io::Write;
    let _bash = crate::tests::testutil::bash_lock();
    let mut child = crate::tests::testutil::bash()
        .arg("-s")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "status {:?}\nstderr: {}\nstdout: {}\nscript:\n{script}",
        out.status,
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).replace('\r', ""), "set number\nset tw=80\n");
}

#[test]
fn host_extras_are_added_to_the_profile_and_survive_save_and_load() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "05-proxy", "export http_proxy=x").unwrap();
    cfg.set_prompt("default", None);
    cfg.toggle_host_snippet("db1", "05-proxy");
    assert_eq!(cfg.host_snippets("db1"), ["05-proxy"]);
    let plain = build_rc(tmp.path(), &cfg, "default");
    let for_db1 = build_rc_for_host(tmp.path(), &cfg, "default", "db1", false);
    let for_other = build_rc_for_host(tmp.path(), &cfg, "default", "web", false);
    assert!(!plain.contains("http_proxy"));
    assert!(for_db1.contains("http_proxy"));
    assert!(for_db1.find("05-proxy").unwrap() < for_db1.find("20-aliases").unwrap(), "sorted by name");
    assert_eq!(for_other, plain);
    cfg.save(tmp.path()).unwrap();
    assert_eq!(Config::load(tmp.path()).unwrap().host_snippets("db1"), ["05-proxy"]);
    cfg.toggle_host_snippet("db1", "05-proxy");
    assert!(cfg.host_snippets("db1").is_empty());
}

#[test]
fn a_snippet_in_both_profile_and_host_is_sent_once() {
    let (tmp, mut cfg) = setup();
    cfg.toggle_host_snippet("h", "20-aliases");
    let rc = build_rc_for_host(tmp.path(), &cfg, "default", "h", false);
    assert_eq!(rc.matches("# --- 20-aliases ---").count(), 1);
}

#[test]
fn a_snippet_that_a_plugin_forces_goes_last_and_the_user_cannot_take_it_off() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "00-nohist", "set +o history").unwrap();
    cfg.set_prompt("default", None);
    cfg.enforced.insert("h".into(), Enforced { snippets: vec!["00-nohist".into()], ..Enforced::default() });
    let rc = build_rc_for_host(tmp.path(), &cfg, "default", "h", false);
    assert_eq!(rc.matches("# --- 00-nohist ---").count(), 1);
    assert!(rc.find("# --- 00-nohist ---").unwrap() > rc.find("# --- 20-aliases ---").unwrap(), "it sorts first by name, but a forced snippet goes after the others");
    assert!(!build_rc_for_host(tmp.path(), &cfg, "default", "other", false).contains("00-nohist"));
    // the user turns a snippet of the profile off, and the plugin forces it
    cfg.toggle_host_without("h", "20-aliases");
    assert!(!build_rc_for_host(tmp.path(), &cfg, "default", "h", false).contains("20-aliases"));
    cfg.enforced.insert("h".into(), Enforced { snippets: vec!["20-aliases".into()], ..Enforced::default() });
    let rc = build_rc_for_host(tmp.path(), &cfg, "default", "h", false);
    assert_eq!(rc.matches("# --- 20-aliases ---").count(), 1, "`without` does not remove a forced snippet");
}

#[test]
fn named_options_can_choose_the_profile_of_a_connection() {
    let (_tmp, mut cfg) = setup();
    cfg.profiles.insert("lean".into(), Default::default());
    cfg.hosts.entry("h".into()).or_default().profile = Some("default".into());
    assert_eq!(cfg.profile_for_with("h", None), Some("default"));
    assert_eq!(cfg.profile_for_with("h", Some("lean")), Some("lean"));
    assert_eq!(cfg.profile_for_with("h", Some("off")), None, "off is a choice");
    assert_eq!(cfg.profile_for_with("h", Some("nope")), Some("default"), "a name that is no profile is left out");
    assert_eq!(cfg.profile_for_with("h", Some("")), Some("default"));
    cfg.enforced.insert("h".into(), Enforced { profile: Some("lean".into()), ..Enforced::default() });
    assert_eq!(cfg.profile_for_with("h", Some("off")), Some("lean"), "a plugin wins");
    let o = ConnOptions { profile: "lean".into(), ..ConnOptions::default() };
    assert!(o.is_set() && o.ssh_args().is_empty());
    assert_eq!(o.summary(), "profile lean");
    assert_eq!(ConnOptions { user: "root".into(), ..o }.summary(), "-l root profile lean");
}

#[test]
fn deleting_a_snippet_forgets_it_everywhere() {
    let (_tmp, mut cfg) = setup();
    cfg.toggle_host_snippet("h", "20-aliases");
    cfg.forget_snippet("20-aliases");
    assert!(cfg.host_snippets("h").is_empty());
    assert!(cfg.profiles["default"].snippets.is_empty());
}

#[test]
fn user_prompt_themes_are_used_and_a_missing_one_is_ignored() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "mine.prompt", "export PS1='mine\\h> '\n").unwrap();
    cfg.toggle_snippet("default", "mine.prompt"); // never sent as a snippet
    cfg.set_prompt("default", Some("mine.prompt"));
    let rc = build_rc(tmp.path(), &cfg, "default");
    let rc = rc.split("# --- sx-theme ---").next().unwrap();
    assert!(rc.ends_with("# --- prompt: mine.prompt ---\nexport PS1='mine\\h> '\n"), "{rc}");
    assert_eq!(rc.matches("export PS1").count(), 1, "sent once, as the theme: {rc}");
    assert!(!rc.contains("# --- mine.prompt ---"), "not sent as a snippet: {rc}");
    cfg.set_prompt("default", Some("gone.prompt"));
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("export PS1"));
}

#[test]
fn prompt_is_saved_per_profile() {
    let (tmp, mut cfg) = setup();
    cfg.add_profile("work").unwrap();
    cfg.set_prompt("work", Some("two-line"));
    cfg.save(tmp.path()).unwrap();
    let loaded = Config::load(tmp.path()).unwrap();
    assert_eq!(loaded.profiles["work"].prompt.as_deref(), Some("two-line"));
    assert_eq!(loaded.profiles["default"].prompt.as_deref(), Some(prompt::DEFAULT_THEME));
}

#[test]
fn old_config_without_prompt_field_still_loads() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("config.toml"), "[profiles.default]\nsnippets = [\"a\"]\n").unwrap();
    let cfg = Config::load(tmp.path()).unwrap();
    assert_eq!(cfg.profiles["default"].prompt, None);
}

#[test]
fn profile_for_falls_back_and_off_works() {
    let (_tmp, mut cfg) = setup();
    assert_eq!(cfg.profile_for("h"), Some("default"));
    cfg.hosts.entry("h".into()).or_default().profile = Some(PROFILE_OFF.into());
    assert_eq!(cfg.profile_for("h"), None);
    cfg.hosts.get_mut("h").unwrap().profile = Some("gone".into());
    assert_eq!(cfg.profile_for("h"), Some("default"));
}

#[test]
fn cycling_walks_off_then_profiles() {
    let (_tmp, mut cfg) = setup();
    cfg.add_profile("work").unwrap();
    // choices: "-", "default", "work"; host starts on default
    cfg.cycle_profile("h", true);
    assert_eq!(cfg.profile_for("h"), Some("work"));
    cfg.cycle_profile("h", true);
    assert_eq!(cfg.profile_for("h"), None);
    cfg.cycle_profile("h", false);
    assert_eq!(cfg.profile_for("h"), Some("work"));
}

#[test]
fn profile_rules() {
    let (_tmp, mut cfg) = setup();
    assert!(cfg.add_profile("bad name").is_err());
    assert!(cfg.add_profile("-").is_err());
    assert!(cfg.add_profile("default").is_err());
    assert!(cfg.delete_profile("default").is_err()); // last one
    cfg.add_profile("work").unwrap();
    cfg.delete_profile("default").unwrap();
    assert_eq!(cfg.default_profile, "work");
}

#[test]
fn duplicate_profile_copies_snippets_and_prompt_independently() {
    let (_tmp, mut cfg) = setup();
    cfg.set_prompt("default", Some("arrow"));
    cfg.duplicate_profile("default", "work").unwrap();
    assert_eq!(cfg.profiles["work"], cfg.profiles["default"]);
    cfg.toggle_snippet("work", "20-aliases");
    cfg.set_prompt("work", None);
    assert_eq!(cfg.profiles["default"].snippets, ["20-aliases"]);
    assert_eq!(cfg.profiles["default"].prompt.as_deref(), Some("arrow"));
    assert!(cfg.profiles["work"].snippets.is_empty());
}

#[test]
fn duplicate_profile_rejects_bad_targets() {
    let (_tmp, mut cfg) = setup();
    assert!(cfg.duplicate_profile("default", "default").is_err()); // exists
    assert!(cfg.duplicate_profile("default", "bad name").is_err());
    assert!(cfg.duplicate_profile("nope", "x").is_err());
    assert_eq!(cfg.profiles.len(), 1);
}

#[test]
fn config_roundtrips_through_toml() {
    let (tmp, mut cfg) = setup();
    cfg.toggle_favorite("srv");
    cfg.mark_used("srv");
    cfg.save(tmp.path()).unwrap();
    assert_eq!(Config::load(tmp.path()).unwrap(), cfg);
}

#[test]
fn bad_snippet_names_are_rejected() {
    let (tmp, _) = setup();
    assert!(write_snippet(tmp.path(), "../evil", "x").is_err());
    assert!(write_snippet(tmp.path(), "", "x").is_err());
    assert!(write_snippet(tmp.path(), ".hidden", "x").is_err());
}

#[test]
fn write_atomic_replaces_file_and_leaves_no_temp() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    write_atomic(&path, b"one").unwrap();
    write_atomic(&path, b"two").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "two");
    let names: Vec<_> = fs::read_dir(tmp.path()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(names, vec![std::ffi::OsString::from("config.toml")]);
}

#[test]
fn a_prompt_snippet_with_only_the_ps1_string_is_wrapped_for_the_server() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "mine.prompt", "\\u@\\h\\$ \n").unwrap();
    cfg.set_prompt("default", Some("mine.prompt"));
    let rc = build_rc(tmp.path(), &cfg, "default");
    let rc = rc.split("# --- sx-theme ---").next().unwrap();
    assert!(rc.ends_with("# --- prompt: mine.prompt ---\nexport PS1='\\u@\\h\\$ '\n"), "{rc}");
    assert_eq!(theme_ps1(tmp.path(), "mine.prompt").as_deref(), Some("\\u@\\h\\$ "));
    assert_eq!(theme_ps1(tmp.path(), "minimal").as_deref(), Some("\\u@\\h:\\w\\$ "));
}

#[test]
fn enabled_vim_snippets_are_joined_into_one_config_in_name_order() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "a.vim", "set number").unwrap();
    write_snippet(tmp.path(), "b.vim", "set ruler
").unwrap();
    write_snippet(tmp.path(), "c.vim", "set off
").unwrap();
    cfg.toggle_snippet("default", "b.vim");
    cfg.toggle_snippet("default", "a.vim");
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert_eq!(rc.matches("__sx_vimrc() {").count(), 1, "{rc}");
    assert!(rc.contains("# --- a.vim, b.vim ---
"), "{rc}");
    assert!(rc.contains("<<'SX_EOF_VIM'
set number
set ruler
SX_EOF_VIM
"), "{rc}");
    assert!(!rc.contains("set off"), "{rc}");
}

#[test]
fn the_vim_presets_are_off_by_default_and_every_name_is_valid() {
    let (tmp, cfg) = setup();
    assert_eq!(cfg.profiles["default"].snippets, ["20-aliases"]);
    for (name, text) in presets::vim_presets() {
        assert!(is_valid_name(name) && name.ends_with(".vim"), "{name}");
        assert!(parse_meta(name, &text).version.is_some(), "{name}");
        assert_eq!(read_snippet(tmp.path(), name).unwrap(), text, "{name}");
    }
    let recommended = read_snippet(tmp.path(), "vim-recommended.vim").unwrap();
    let basic = read_snippet(tmp.path(), "vim-basic.vim").unwrap();
    assert!(without_front_matter(&recommended).starts_with(without_front_matter(&basic)));
}

#[test]
fn no_vim_preset_sets_hidden() {
    for (name, text) in presets::vim_presets() {
        assert!(!text.lines().any(|l| l.trim_start().starts_with("set hidden")), "{name}");
    }
}

#[test]
fn every_vim_preset_is_highlighted_character_for_character() {
    for (name, text) in presets::vim_presets() {
        let lines: Vec<String> = text.lines().map(String::from).collect();
        let kinds = crate::highlight::highlight_vim(&lines);
        for (l, k) in lines.iter().zip(&kinds) {
            assert_eq!(l.chars().count(), k.len(), "{name}: {l}");
        }
    }
}

#[test]
fn missing_presets_are_added_off_and_existing_files_are_kept() {
    let (tmp, cfg) = setup();
    assert!(add_missing_presets(tmp.path()).unwrap().is_empty());
    delete_snippet(tmp.path(), "vim-keys.vim").unwrap();
    write_snippet(tmp.path(), "vim-basic.vim", "set mine").unwrap();
    assert_eq!(add_missing_presets(tmp.path()).unwrap(), ["vim-keys.vim"]);
    assert_eq!(read_snippet(tmp.path(), "vim-basic.vim").unwrap(), "set mine");
    assert!(list_snippets(tmp.path()).contains(&"vim-keys.vim".to_string()));
    assert_eq!(Config::load(tmp.path()).unwrap(), cfg, "no profile changed");
}

#[test]
fn host_options_become_ssh_arguments_before_the_host() {
    let prefs = HostPrefs {
        user: "root".into(),
        port: "2222".into(),
        identity: " ~/.ssh/work ".into(),
        jump: "bastion".into(),
        args: "-o ForwardAgent=yes".into(),
        ..HostPrefs::default()
    };
    assert!(prefs.has_overrides());
    assert_eq!(
        prefs.ssh_args(),
        ["-l", "root", "-p", "2222", "-i", "~/.ssh/work", "-J", "bastion", "-o", "ForwardAgent=yes"]
    );
    assert!(!HostPrefs::default().has_overrides());
    assert!(HostPrefs::default().ssh_args().is_empty());
}

#[test]
fn extra_arguments_are_split_like_a_shell_would_for_simple_cases() {
    assert_eq!(split_args("  -v   -o  A=b "), ["-v", "-o", "A=b"]);
    assert_eq!(split_args(r#"-o "ProxyCommand ssh -W %h:%p jump" -L '8080:localhost:80'"#), [
        "-o",
        "ProxyCommand ssh -W %h:%p jump",
        "-L",
        "8080:localhost:80"
    ]);
    assert_eq!(split_args("a '' b"), ["a", "", "b"], "an empty quoted word is kept");
    assert!(split_args("   ").is_empty());
}

#[test]
fn host_options_are_saved_only_when_set() {
    let (tmp, mut cfg) = setup();
    cfg.hosts.entry("box".into()).or_default().user = "root".into();
    cfg.save(tmp.path()).unwrap();
    let text = std::fs::read_to_string(tmp.path().join("config.toml")).unwrap();
    assert!(text.contains("user = \"root\""), "{text}");
    assert!(!text.contains("port") && !text.contains("identity") && !text.contains("jump"), "{text}");
    assert_eq!(Config::load(tmp.path()).unwrap().hosts["box"].user, "root");
}

#[test]
fn named_option_sets_round_trip_and_old_configs_still_load() {
    let (tmp, mut cfg) = setup();
    let prefs = cfg.hosts.entry("box".into()).or_default();
    prefs.user = "me".into();
    prefs.options.insert("root".into(), ConnOptions { user: "root".into(), jump: "bastion".into(), ..ConnOptions::default() });
    cfg.save(tmp.path()).unwrap();
    let loaded = Config::load(tmp.path()).unwrap();
    assert_eq!(loaded.hosts["box"].options["root"].summary(), "-l root -J bastion");
    assert_eq!(loaded.hosts["box"].user, "me");
    assert!(loaded.hosts["box"].has_overrides());

    // A config saved before options existed has only the default options.
    std::fs::write(tmp.path().join("config.toml"), "[hosts.old]\nuser = \"root\"\nport = \"2200\"\n").unwrap();
    let old = Config::load(tmp.path()).unwrap();
    assert!(old.hosts["old"].options.is_empty());
    assert_eq!(old.hosts["old"].ssh_args(), ["-l", "root", "-p", "2200"]);
    assert_eq!(ConnOptions::default().summary(), "no options");
}

#[test]
fn sx_theme_switches_between_the_built_in_and_your_own_themes() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "mine.prompt", "export PS1='mine> '\n").unwrap();
    cfg.profiles.get_mut("default").unwrap().themes =
        prompt::THEMES.iter().map(|(n, _)| n.to_string()).chain(["mine.prompt".to_string()]).collect();
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("sx-theme() {"), "{rc}");
    for (name, _) in prompt::THEMES {
        assert!(rc.contains(&format!("'{name}') cat <<")), "{name}");
    }
    assert!(rc.contains("'mine.prompt') cat <<"), "{rc}");
    let list = rc.split("complete -W '").nth(1).and_then(|s| s.split("' sx-theme sxt").next()).expect("the completion list");
    let words: Vec<&str> = list.split(' ').collect();
    assert!(words.contains(&"mine.prompt"), "{list}");
    assert!(words.windows(2).all(|w| w[0].to_lowercase() <= w[1].to_lowercase()), "A to Z: {list}");
    assert!(rc.contains("alias sxt=sx-theme\n"), "{rc}");
    cfg.set_prompt("default", None);
    assert!(build_rc(tmp.path(), &cfg, "default").contains("sx-theme() {"), "listed themes keep the switcher");
    cfg.profiles.get_mut("default").unwrap().themes.clear();
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("sx-theme"), "no theme, no switcher");
}

#[test]
fn sx_theme_offers_only_the_profile_theme_and_the_ones_it_lists() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "mine.prompt", "export PS1='mine> '\n").unwrap();
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("'fino') cat <<"), "the profile's own theme is always there");
    assert!(!rc.contains("'minimal') cat <<") && !rc.contains("'mine.prompt') cat <<"), "{rc}");
    cfg.toggle_theme("default", "minimal");
    cfg.toggle_theme("default", "mine.prompt");
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("'minimal') cat <<") && rc.contains("'mine.prompt') cat <<") && rc.contains("'fino') cat <<"));
    assert_eq!(rc.matches("') cat <<").count(), 3, "{rc}");
    cfg.toggle_theme("default", "minimal");
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("'minimal') cat <<"));
    let text = toml::to_string(&cfg).unwrap();
    assert!(text.contains("themes = [\"mine.prompt\"]"), "{text}");
    cfg.toggle_theme("default", "mine.prompt");
    assert!(!toml::to_string(&cfg).unwrap().contains("themes"), "an empty list is not written");
}

#[test]
fn clip_is_always_sent_and_writes_osc_52_to_the_terminal() {
    let (tmp, mut cfg) = setup();
    cfg.set_prompt("default", None);
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("# --- clip ---\nclip() {"), "{rc}");
    assert!(rc.contains(r"\033]52;c;%s\a") && rc.contains(">/dev/tty"), "{rc}");
}

#[test]
fn the_title_hook_is_sent_last_and_only_once() {
    let (tmp, cfg) = setup();
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert_eq!(rc.matches("__sx_title() {").count(), 1, "{rc}");
    assert!(rc.contains(r"\033]0;[sx] %s%s@%s: %s\a"), "{rc}");
    assert!(rc.find("# --- title ---").unwrap() > rc.find("# --- prompt: ").unwrap(), "{rc}");
    assert!(rc.contains("return $s; }"), "the hook must keep $?: {rc}");
    assert!(rc.contains(r#"PS1="$PS1\[\$($__sx_tc)\]\[\e]133;B\a\]""#), "the title goes last in PS1: {rc}");
    assert!(!rc.contains("__sx_t()") && !rc.contains("export -f"), "no function: sudo -i drops them: {rc}");
    assert!(rc.contains("eval \"$t\"; __sx_ps1; __sx_theme_cur=$1\n}"), "sx-theme re-adds it and remembers the name: {rc}");
    assert!(rc.contains("'') __sx_theme_show; return;;") && rc.contains("-l|--list)"), "{rc}");
}

#[test]
fn the_theme_preview_drops_the_carriage_return_bash_puts_in_a_prompt_newline() {
    let (tmp, cfg) = setup();
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains(r"p=${p//[$'\001\002\r']/}"), "{rc}");
}

#[test]
fn the_prompt_is_marked_with_osc_133() {
    let (tmp, cfg) = setup();
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains(r"PS1='\[\e]133;A\a\]'$PS1"), "A starts the prompt: {rc}");
    assert!(rc.contains(r"\[\e]133;B\a\]"), "B ends it: {rc}");
    assert!(rc.contains(r"PS0=${PS0-}'\e]133;C\a'"), "C starts the output: {rc}");
    assert!(rc.contains(r"\033]133;D;%s\a"), "D ends the command: {rc}");
}

fn rc_with_switches(title: bool, marks: bool) -> String {
    let (tmp, mut cfg) = setup();
    let p = cfg.profiles.get_mut("default").unwrap();
    (p.title, p.marks) = (title, marks);
    build_rc(tmp.path(), &cfg, "default")
}

#[test]
fn a_profile_can_turn_the_window_title_off_and_keep_the_marks() {
    let rc = rc_with_switches(false, true);
    // `sx-zsh` mentions `$__sx_tc` in the translator, so the title is told by its definition
    assert!(!rc.contains("__sx_tc='") && !rc.contains(r"\033]0;"), "no title: {rc}");
    assert!(rc.contains(r#"PS1="$PS1\[\e]133;B\a\]""#), "B still ends the prompt: {rc}");
    assert!(rc.contains("133;A") && rc.contains("133;C") && rc.contains("133;D"), "{rc}");
}

#[test]
fn a_profile_can_turn_the_marks_off_and_keep_the_title() {
    let rc = rc_with_switches(true, false);
    assert!(rc.contains(r"\033]0;[sx] "), "{rc}");
    assert!(rc.contains(r#"PS1="$PS1\[\$($__sx_tc)\]""#), "{rc}");
    assert!(!rc.contains("133;"), "no marks: {rc}");
    assert!(rc.contains("return $s; }"), "the hook must keep $?: {rc}");
}

#[test]
fn a_profile_with_both_switched_off_sends_no_title_and_no_marks() {
    let rc = rc_with_switches(false, false);
    assert!(!rc.contains("__sx_tc='") && !rc.contains("133;"), "no title and no marks: {rc}");
}

#[test]
fn the_terminal_switches_are_written_to_config_toml_only_when_off() {
    let (_tmp, mut cfg) = setup();
    let on = toml::to_string(&cfg).unwrap();
    assert!(!on.contains("title") && !on.contains("marks"), "{on}");
    cfg.profiles.get_mut("default").unwrap().marks = false;
    let off = toml::to_string(&cfg).unwrap();
    assert!(off.contains("marks = false") && !off.contains("title"), "{off}");
    let back: Config = toml::from_str(&off).unwrap();
    assert!(back.profiles["default"].title && !back.profiles["default"].marks);
}

#[test]
fn each_switch_works_in_a_real_bash() {
    if !bash_at_least(4, 4) {
        return;
    }
    let script = "cd /tmp; false; __sx_title; echo \"status=$?\"; t=${PS1@P}\n\
        case $t in *'0;[sx] '*) echo TITLE;; esac\n\
        case $t in *'133;'*) echo MARKS;; esac\n";
    let on = run_in_rc_with(|_| {}, "", script).unwrap().0;
    assert!(on.contains("TITLE") && on.contains("MARKS") && on.contains("status=1"), "{on}");
    let no_title = run_in_rc_with(|c| c.profiles.get_mut("default").unwrap().title = false, "", script).unwrap().0;
    assert!(!no_title.contains("TITLE") && no_title.contains("MARKS") && no_title.contains("status=1"), "{no_title}");
    let no_marks = run_in_rc_with(|c| c.profiles.get_mut("default").unwrap().marks = false, "", script).unwrap().0;
    assert!(no_marks.contains("TITLE") && !no_marks.contains("MARKS") && no_marks.contains("status=1"), "{no_marks}");
}

#[test]
fn the_job_count_goes_in_the_prompt_before_the_symbol_whatever_the_switches_say() {
    let rc = rc_with_switches(false, false);
    assert!(rc.contains("__sx_env_badge=$__sx_env_badge'${__sx_jobs}'"), "{rc}");
    assert!(rc.contains("set -- $(jobs -rp) $(jobs -sp)") && rc.contains("return $s; }"), "{rc}");
    assert!(!rc.contains("133;") && !rc.contains(r"]0;"), "the other switches stay off: {rc}");
}

#[test]
fn the_job_count_shows_the_jobs_of_the_shell_in_a_real_bash() {
    if !bash_at_least(4, 4) {
        return;
    }
    let script = "false; __sx_title; echo \"status=$?\"; t=${PS1@P}\n\
        case $t in *'↓'*) echo EARLY;; esac\n\
        sleep 30 & sleep 30 &\n\
        __sx_title; t=${PS1@P}\n\
        case $t in *'↓2 '*) echo TWO;; esac\n\
        kill $(jobs -p); wait 2>/dev/null; __sx_title; t=${PS1@P}\n\
        case $t in *'↓'*) echo LATE;; esac\n";
    let on = run_in_rc_with(|_| {}, "", script).unwrap().0;
    assert!(on.contains("status=1") && on.contains("TWO") && !on.contains("EARLY") && !on.contains("LATE"), "{on}");
}

#[test]
fn colorterm_is_created_off_and_sets_truecolor_when_turned_on() {
    let (tmp, mut cfg) = setup();
    assert_eq!(read_snippet(tmp.path(), "colorterm").unwrap().lines().last(), Some("export COLORTERM=truecolor"));
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("COLORTERM"), "off by default");
    cfg.toggle_snippet("default", "colorterm");
    assert!(build_rc(tmp.path(), &cfg, "default").contains("export COLORTERM=truecolor\n"));
    // `sx init --presets` brings it back for a setup that has no such file.
    fs::remove_file(snippets_dir(tmp.path()).join("colorterm.sh")).unwrap();
    assert_eq!(add_missing_presets(tmp.path()).unwrap(), ["colorterm"]);
}

#[test]
fn no_history_is_created_off_and_unsets_histfile_when_turned_on() {
    let (tmp, mut cfg) = setup();
    assert_eq!(read_snippet(tmp.path(), "no-history").unwrap().lines().last(), Some("unset HISTFILE"));
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("unset HISTFILE"), "off by default");
    cfg.toggle_snippet("default", "no-history");
    assert!(build_rc(tmp.path(), &cfg, "default").contains("unset HISTFILE
"));
    fs::remove_file(snippets_dir(tmp.path()).join("no-history.sh")).unwrap();
    assert_eq!(add_missing_presets(tmp.path()).unwrap(), ["no-history"]);
}

#[test]
fn every_shell_preset_is_created_off_and_comes_back_when_deleted() {
    let (tmp, cfg) = setup();
    let names = ["cmd-colors", "dir-keys", "man-colors", "utf8", "completion-colors.inputrc", "history-search.inputrc", "keys-fix.inputrc", "menu-complete.inputrc", "no-bell.inputrc", "sudo-esc.inputrc"];
    let rc = build_rc(tmp.path(), &cfg, "default");
    for name in names {
        let text = read_snippet(tmp.path(), name).unwrap();
        assert!(parse_meta(name, &text).description.is_some(), "{name}: {text}");
        assert!(!rc.contains(&text), "{name} is off by default");
        fs::remove_file(snippets_dir(tmp.path()).join(snippet_file(name))).unwrap();
    }
    assert_eq!(add_missing_presets(tmp.path()).unwrap(), names);
}

#[test]
fn a_tagged_host_gets_its_environment_in_the_payload_and_other_hosts_do_not() {
    let (tmp, mut cfg) = setup();
    cfg.add_env("prod", Env::new("red", &["*prod*"])).unwrap();
    cfg.set_env("web-prod-1", Some("prod"));
    let tagged = build_rc_for_host(tmp.path(), &cfg, "default", "web-prod-1", false);
    assert!(tagged.contains(r"__sx_env_badge='\[\e[1;97;41m\] PROD \[\e[0m\] '"), "{tagged}");
    assert!(tagged.contains("__sx_env_label='PROD'"), "{tagged}");
    let other = build_rc_for_host(tmp.path(), &cfg, "default", "web-prod-2", false);
    assert!(other.contains("__sx_env_badge=''\n__sx_env_label=''\n"), "{other}");
    // only a tag counts, the name patterns just suggest
    assert_eq!(cfg.suggest_env("web-prod-2"), Some("prod"));
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("PROD"));
}

#[test]
fn sx_sudo_is_always_sent_and_passes_the_payload_on_stdin_not_in_the_arguments() {
    let (tmp, cfg) = setup();
    let rc = build_rc(tmp.path(), &cfg, "default");
    let at = rc.find("# --- sx-sudo ---").expect("the sx-sudo block");
    let block = &rc[at..];
    assert!(block.contains("sx-sudo() {"), "{block}");
    // sudo logs its arguments, so the payload goes through a pipe
    assert!(block.contains("printf '%s\\n%s\\n' \"$__sx_payload\" \"${__sx_theme_cur-}\" | sudo -H -u \"$u\" bash -c"), "{block}");
    assert!(block.contains("-i <&1'") && !block.contains("</dev/tty"), "tmux needs the real tty name: {block}");
}

/// Runs `script` in an interactive bash that has loaded the rc of the default profile with a prompt
/// theme, as the server does. `None` when there is no bash. Returns stdout and stderr.
fn run_in_rc(script: &str) -> Option<(String, String)> {
    run_in_rc_after("", script)
}

/// [`run_in_rc`] with `before` run first, for example to set an environment variable the rc reads.
fn run_in_rc_after(before: &str, script: &str) -> Option<(String, String)> {
    run_in_rc_with(|_| {}, before, script)
}

/// [`run_in_rc_after`] with `edit` applied to the config first, for example to switch a profile option.
fn run_in_rc_with(edit: impl FnOnce(&mut Config), before: &str, script: &str) -> Option<(String, String)> {
    use std::io::Write;
    if !bash_at_least(3, 0) {
        return None;
    }
    let (tmp, mut cfg) = setup();
    cfg.set_prompt("default", Some("fino"));
    cfg.profiles.get_mut("default").unwrap().themes = prompt::THEMES.iter().map(|(n, _)| n.to_string()).collect();
    edit(&mut cfg);
    let rc = build_rc(tmp.path(), &cfg, "default");
    let _bash = crate::tests::testutil::bash_lock();
    let mut child = crate::tests::testutil::bash()
        .arg("--norc")
        .arg("-i")
        .env("LANG", "C.UTF-8")
        .env("HOME", tmp.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(format!("{before}\n{rc}\n{script}").as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    Some((String::from_utf8_lossy(&out.stdout).replace('\r', ""), String::from_utf8_lossy(&out.stderr).to_string()))
}

#[test]
fn every_sx_command_answers_help_and_refuses_an_unknown_option() {
    let Some((out, _)) = run_in_rc("sx-theme --help
echo ---
sxt -h
echo ---
sx-sudo --help
echo ---
clip -h
echo ---
sx-info --help
echo ---
sx-theme -x
echo \"rc=$?\"
sx-sudo -x
echo \"rc=$?\"
clip --nope
echo \"rc=$?\"
sx-info -x
echo \"rc=$?\"
") else { return };
    // The prompt marks around the output are not part of what is checked.
    assert_eq!(out.matches("usage: sx-theme [name]").count(), 2, "sx-theme and sxt: {out}");
    assert!(out.contains("-l, --list   list the theme names"), "{out}");
    assert!(out.contains("usage: sx-sudo [user]") && out.contains("like sudo -i"), "{out}");
    assert!(out.contains("usage: clip [text]") && out.contains("cat file | clip"), "{out}");
    assert!(out.contains("usage: sx-info") && out.contains("the payload size"), "{out}");
    assert_eq!(out.matches("rc=1").count(), 4, "an unknown option fails: {out}");
}

#[test]
fn sx_info_shows_the_profile_the_prompt_and_the_snippets() {
    let Some((out, _)) = run_in_rc_after("__sx_payload=abcdef", "sx-info\necho ---\nsx-theme -l >/dev/null; sx-theme robbyrussell; sx-info\n") else { return };
    let first = out.split("---").next().unwrap();
    // the prompt marks can sit in front of the first line
    let line = |label: &str| first.lines().find_map(|l| l.find(label).map(|i| l[i..].to_string())).unwrap_or_else(|| panic!("no {label} line: {out}"));
    assert!(line("sx version").contains(env!("CARGO_PKG_VERSION")), "{out}");
    assert!(line("profile").ends_with("default"), "{out}");
    assert!(line("prompt").ends_with("fino"), "{out}");
    assert!(line("shell snippets").ends_with("20-aliases"), "{out}");
    assert!(line("payload").ends_with("6 bytes, compressed"), "{out}");
    assert!(line("server").len() > "server".len(), "{out}");
    assert!(!first.contains("\nvim "), "no vim line without a vim snippet: {out}");
    let after = out.rsplit("---").next().unwrap();
    assert!(after.lines().any(|l| l.contains("prompt ") && l.ends_with("robbyrussell")), "sx-theme changes the prompt line: {out}");
}

#[test]
fn sx_info_lists_the_guarded_commands_only_when_there_are_some() {
    let Some((out, _)) = run_in_rc_after("__sx_payload=abcdef", "sx-info
echo ---
__sx_guard_patterns=('rm -r*' 'shutdown*')
sx-info
") else { return };
    let (before, after) = out.split_once("---").unwrap();
    assert!(!before.contains("guarded"), "no guarded line without a guard: {out}");
    assert!(after.lines().any(|l| l.contains("guarded commands") && l.ends_with("rm -r*, shutdown*")), "{out}");
}

#[test]
fn sx_info_is_colored_only_on_a_terminal() {
    // the test reads a pipe, so there is no color
    let Some((out, _)) = run_in_rc_after("__sx_payload=abcdef", "sx-info\n") else { return };
    // the prompt marks are escapes too, but they are not colors
    assert!(!out.contains("\u{1b}[") && out.contains("profile"), "no color on a pipe: {out}");
}

#[test]
fn sx_info_refuses_to_run_in_a_shell_that_sx_did_not_start() {
    let Some((out, err)) = run_in_rc("sx-info; echo \"rc=$?\"\n") else { return };
    assert!(err.contains("sx-info: this shell was not started by sx") && out.contains("rc=1"), "{out}{err}");
}

#[test]
fn dir_keys_go_back_and_forward_through_the_directories_you_visited() {
    if !bash_at_least(3, 0) {
        return;
    }
    use std::io::Write;
    let (tmp, mut cfg) = setup();
    cfg.toggle_snippet("default", "dir-keys");
    let rc = build_rc(tmp.path(), &cfg, "default");
    let script = "mkdir -p /tmp/sxdk/a/b; cd /tmp/sxdk; __sx_dk_track; cd a; __sx_dk_track; cd b; __sx_dk_track; \
        __sx_dk_prev; __sx_dk_track; pwd; __sx_dk_prev; __sx_dk_track; pwd; __sx_dk_next; __sx_dk_track; pwd; \
        __sx_dk_up; __sx_dk_track; pwd; __sx_dk_next; __sx_dk_track; pwd; echo back=${#__sx_dk_back[@]} fwd=${#__sx_dk_fwd[@]}\n";
    let _bash = crate::tests::testutil::bash_lock();
    let Ok(mut child) = crate::tests::testutil::bash()
        .arg("--norc")
        .arg("-i")
        .env("HOME", tmp.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    child.stdin.take().unwrap().write_all(format!("{rc}\n{script}").as_bytes()).unwrap();
    let out = String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout).replace('\r', "");
    let dirs: Vec<&str> = out.lines().filter_map(|l| l.find("/tmp/sxdk").map(|i| &l[i..])).collect();
    // back to a, back to /tmp/sxdk, forward to a, up to /tmp/sxdk (clears forward), forward does nothing.
    // The start directory, /tmp/sxdk and a are what is left to go back to.
    assert_eq!(dirs, ["/tmp/sxdk/a", "/tmp/sxdk", "/tmp/sxdk/a", "/tmp/sxdk", "/tmp/sxdk"], "{out}");
    assert!(out.contains("back=3 fwd=0"), "{out}");
}

#[test]
fn inputrc_snippets_are_applied_line_by_line_with_their_if_rules() {
    if !bash_at_least(4, 4) {
        return;
    }
    use std::io::Write;
    let (tmp, mut cfg) = setup();
    for n in ["history-search.inputrc", "completion-colors.inputrc", "menu-complete.inputrc", "no-bell.inputrc", "sudo-esc.inputrc"] {
        cfg.toggle_snippet("default", n);
    }
    let rc = build_rc(tmp.path(), &cfg, "default");
    let script = "bind -P | grep -a 'history-search-backward can be found'; bind -P | grep -a 'menu-complete-backward can be found'; bind -v | grep -a 'menu-complete-display-prefix'; bind -v | grep -a 'bell-style'; bind -v | grep -a 'colored-stats'; bind -s | grep -a -c asudo
";
    let _bash = crate::tests::testutil::bash_lock();
    let Ok(mut child) = crate::tests::testutil::bash()
        .arg("--norc")
        .arg("-i")
        .env("HOME", tmp.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    child.stdin.take().unwrap().write_all(format!("{rc}
{script}").as_bytes()).unwrap();
    let out = String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout).replace('\r', "");
    assert!(out.contains("history-search-backward can be found on"), "{out}");
    assert!(out.contains("menu-complete-backward can be found on") && out.contains("set menu-complete-display-prefix on"), "{out}");
    assert!(out.contains("set bell-style none"), "{out}");
    assert!(out.contains("set colored-stats on"), "the version rule is true: {out}");
    assert!(out.lines().any(|l| l.trim_end().ends_with('1')), "the emacs rule is true, so sudo-esc is bound: {out}");
}

#[test]
fn the_title_runs_inside_ps1_with_no_function_and_keeps_the_status() {
    if !bash_at_least(4, 4) {
        return;
    }
    // `sudo -i` and tmux start shells that have none of our functions, so the title is plain code in PS1
    let script = "cd /tmp; false; __sx_title; echo \"status=$?\"; t=${PS1@P}; case $t in *'0;[sx] '*'@'*': /tmp'*) echo TITLE_OK;; *) echo TITLE_MISSING;; esac\n";
    let Some((out, err)) = run_in_rc(script) else { return };
    assert!(out.contains("TITLE_OK") && !out.contains("TITLE_MISSING"), "{out}");
    assert!(!err.contains("command not found"), "{err}");
}

#[test]
fn the_theme_preview_still_shows_a_demo_branch_and_status() {
    if !bash_at_least(4, 4) {
        return;
    }
    let Some((out, err)) = run_in_rc("sx-theme
") else { return };
    assert!(!err.contains("command not found"), "{err}");
    assert!(out.contains("(main)") && out.contains("✗1"), "{out}");
    // made-up names, so a long real hostname cannot break the boxes
    assert!(out.contains("you") && out.contains("server") && out.contains("~/app"), "{out}");
}

#[test]
fn the_theme_chosen_with_sx_theme_is_remembered_and_carried_into_the_sx_sudo_shell() {
    // what sx-sudo passes: the name in SX_THEME, set before the rc of the new shell runs
    let Some((out, err)) = run_in_rc("sx-theme\nsx-theme minimal\necho \"cur=$__sx_theme_cur\"\n") else { return };
    assert!(!err.contains("command not found"), "{err}");
    assert!(out.contains("cur=minimal"), "{out}");

    let Some((out, _)) = run_in_rc_after("export SX_THEME=minimal", "echo \"ps1=[$PS1]\"\necho \"left=${SX_THEME-unset}\"\n") else { return };
    assert!(out.contains(r"ps1=[\u@\h:\w\$ ") || out.contains(r"ps1=[\[\e]133;A"), "{out}");
    assert!(out.contains("left=unset"), "the variable does not leak to commands: {out}");
    assert!(!out.contains("0;35m"), "the profile's own theme (fino) is replaced: {out}");

    // an unknown name changes nothing and prints nothing
    let Some((out, err)) = run_in_rc_after("export SX_THEME=nope", "echo \"left=${SX_THEME-unset}\"\n") else { return };
    // stderr also holds what the terminal echoes, and the rc has "no theme named $1" in it
    assert!(out.contains("left=unset") && !err.contains("no theme named nope"), "{out}{err}");
}

#[test]
fn sx_tmux_gives_every_window_the_rc_and_keeps_your_own_tmux_config() {
    let Some((out, err)) = run_in_rc("sx-tmux --help\n__sx_tmux_conf\nsx-tmux -V\necho \"rc=$?\"\n") else { return };
    assert!(!err.contains("command not found"), "{err}");
    assert!(out.contains("usage: sx-tmux [tmux arguments]"), "{out}");
    // the pane starts the rc from SX_RC, and falls back to the login shell without it
    assert!(out.contains(r#"set -g default-command 'bash -c "[ -n \"\$SX_RC\" ] && exec bash --rcfile <("#), "{out}");
    assert!(out.contains(r#"exec \"\$SHELL\" -l"#), "{out}");
    // without a tmux snippet the server's own tmux config is loaded
    assert!(out.contains("source-file -q /etc/tmux.conf"), "{out}");
    // outside a shell that sx started there is no payload to hand over
    assert!(err.contains("sx-tmux: this shell was not started by sx") && out.contains("rc=1"), "{out}{err}");
}

#[test]
fn sx_zsh_translates_the_bash_prompt_into_a_zsh_prompt() {
    let Some((out, err)) = run_in_rc(
        // the echo is on the same line, because the prompt marks are printed between two lines
        r#"__sx_zsh_ps1 '\u@\h:\w\$ '; echo
__sx_zsh_ps1 '\[\e[1;31m\]\W\[\e[0m\] 50% \\ \D{%H:%M}\n\# '; echo
__sx_zsh_ps1 '\q\'; echo
__sx_env_label=PROD; __sx_tc='printf "\033]0;x %s\a" y'; __sx_zsh_ps1 '\[$('"$__sx_tc"')\]\$ '; echo
"#,
    ) else {
        return;
    };
    assert!(!err.contains("command not found"), "{err}");
    assert!(out.contains("%n@%m:%~%(!.#.$) \n"), "{out}");
    let esc = '\u{1b}';
    assert!(out.contains(&format!("%{{{esc}[1;31m%}}%1~%{{{esc}[0m%}} 50%% \\ %D{{%H:%M}}\n%i ")), "{out}");
    assert!(out.contains("q\n"), "an escape it does not know loses its backslash: {out}");
    // the title that sx adds to PS1 runs a bash variable, so zsh gets the same title in its own words
    assert!(out.contains(&format!("%{{{esc}]0;[sx] PROD %n@%m: %~\u{7}%}}%(!.#.$) \n")), "{out}");
}

#[test]
fn sx_zsh_has_a_help_text_and_says_when_zsh_is_missing() {
    let Some((out, err)) = run_in_rc("sx-zsh --help\nsx-zsh -x\necho \"rc=$?\"\nPATH=/nonexistent sx-zsh\necho \"rc=$?\"\n") else { return };
    assert!(out.contains("usage: sx-zsh") && out.contains("no aliases"), "{out}");
    assert!(err.contains("sx-zsh: unknown option -x, see sx-zsh --help"), "{err}");
    assert!(err.contains("sx-zsh: zsh is not installed on this server"), "{err}");
    assert_eq!(out.matches("rc=1").count(), 2, "{out}");
}

#[test]
fn sx_tmux_puts_its_default_command_before_your_config_so_yours_wins() {
    let Some((out, _)) = run_in_rc("__sx_tmux_conf\n") else { return };
    let ours = out.find("set -g default-command").expect("our default-command");
    let theirs = out.find("source-file -q /etc/tmux.conf").expect("the server config");
    assert!(ours < theirs, "{out}");
}

#[test]
fn a_host_can_leave_out_a_snippet_of_its_profile() {
    let (tmp, mut cfg) = setup();
    cfg.toggle_host_without("h", "20-aliases");
    assert_eq!(cfg.host_without("h"), ["20-aliases"]);
    assert!(!build_rc_for_host(tmp.path(), &cfg, "default", "h", false).contains("# --- 20-aliases ---"));
    assert!(build_rc_for_host(tmp.path(), &cfg, "default", "other", false).contains("# --- 20-aliases ---"));
    cfg.save(tmp.path()).unwrap();
    assert_eq!(Config::load(tmp.path()).unwrap().host_without("h"), ["20-aliases"]);
    cfg.forget_snippet("20-aliases");
    assert!(cfg.host_without("h").is_empty());
    cfg.toggle_host_without("h", "x");
    cfg.toggle_host_without("h", "x");
    assert!(cfg.host_without("h").is_empty());
}

#[test]
fn front_matter_gives_the_description_and_is_never_sent() {
    let (tmp, cfg) = setup();
    let text = "---\ndescription: \"Short aliases\"\nauthor: me\n---\nalias ll='ls -l'\n";
    write_snippet(tmp.path(), "20-aliases", text).unwrap();
    assert_eq!(snippet_meta(tmp.path(), "20-aliases").description.as_deref(), Some("Short aliases"));
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("alias ll='ls -l'"), "{rc}");
    assert!(!rc.contains("description:") && !rc.contains("author:"), "{rc}");
}

#[test]
fn without_front_matter_the_first_comment_line_is_the_description() {
    assert_eq!(parse_meta("a", "# Colored ls\nalias x=y\n").description.as_deref(), Some("Colored ls"));
    let nerd = |v: &str| parse_meta("a.prompt", &format!("---\nnerd-font: {v}\n---\nexport PS1='> '\n")).nerd_font;
    assert_eq!((nerd("yes"), nerd("True"), nerd("no"), nerd("false"), nerd("maybe")), (Some(true), Some(true), Some(false), Some(false), None));
    assert_eq!(parse_meta("a.prompt", "# nerd-font: yes\nexport PS1='> '\n").nerd_font, None);
    assert_eq!(parse_meta("a.vim", "\" Vim basics\nset number\n").description.as_deref(), Some("Vim basics"));
    assert_eq!(parse_meta("a.inputrc", "# Tab cycles\n").description.as_deref(), Some("Tab cycles"));
    assert_eq!(parse_meta("a", "#!/bin/sh\necho\n").description, None, "a shebang is not a description");
    assert_eq!(parse_meta("a", "alias x=y\n# later\n").description, None, "only the first line counts");
    assert_eq!(parse_meta("a", "").description, None);
}

#[test]
fn front_matter_wins_over_a_comment_and_unknown_keys_are_ignored() {
    let text = "---\ndescription: From the front matter\nfuture: 1\n---\n# From a comment\n";
    assert_eq!(parse_meta("a", text).description.as_deref(), Some("From the front matter"));
    let no_description = "---\nauthor: me\n---\n# From a comment\n";
    assert_eq!(parse_meta("a", no_description).description, None);
    assert_eq!(without_front_matter(no_description), "# From a comment\n");
}

#[test]
fn front_matter_needs_a_closing_line_and_the_first_line() {
    let open = "---\ndescription: x\nalias a=b\n";
    assert_eq!(without_front_matter(open), open, "no closing line: all of it is text");
    let later = "# hi\n---\ndescription: x\n---\n";
    assert_eq!(without_front_matter(later), later);
    assert_eq!(without_front_matter("---\r\ndescription: x\r\n---\r\nbody\r\n"), "body\r\n");
}

#[test]
fn front_matter_is_removed_from_vim_and_prompt_snippets_too() {
    let (tmp, mut cfg) = setup();
    write_snippet(tmp.path(), "v.vim", "---\ndescription: Numbers\n---\nset number\n").unwrap();
    cfg.profiles.get_mut("default").unwrap().snippets.push("v.vim".into());
    let rc = build_rc(tmp.path(), &cfg, "default");
    assert!(rc.contains("set number") && !rc.contains("description:"), "{rc}");
    write_snippet(tmp.path(), "p.prompt", "---\ndescription: Mine\n---\nexport PS1='mine> '\n").unwrap();
    assert!(theme_ps1(tmp.path(), "p.prompt").is_some_and(|p| p.contains("mine> ") && !p.contains("description")));
    assert!(theme_text(tmp.path(), "p.prompt").is_some_and(|t| !t.contains("description")));
}

#[test]
fn every_preset_has_a_description_and_a_version_in_its_front_matter() {
    for (name, text) in presets::all() {
        let meta = parse_meta(name, &text);
        assert!(meta.description.as_deref().is_some_and(|d| !d.is_empty() && !d.starts_with("sx ")), "{name}: {text}");
        assert_eq!(meta.version, Some(presets::version_of(name)), "{name}");
        assert!(text.contains("
version: 1.0
"), "{name}: x.y form");
        assert!(!without_front_matter(&text).contains("sx ") || name == "vim-recommended.vim", "{name}: the note moved");
    }
}

#[test]
fn an_older_preset_is_replaced_and_a_newer_or_unversioned_file_is_kept() {
    let (tmp, mut cfg) = setup();
    cfg.toggle_snippet("default", "colorterm");
    let old = "---\ndescription: old\nversion: 0.9\n---\nexport COLORTERM=old\n";
    write_snippet(tmp.path(), "colorterm", old).unwrap();
    write_snippet(tmp.path(), "no-history", "---\ndescription: mine\nversion: 99.0\n---\nmine\n").unwrap();
    write_snippet(tmp.path(), "utf8", "# my own utf8\nmine\n").unwrap();
    assert_eq!(update_presets(tmp.path()).unwrap(), [("colorterm".to_string(), Version::new(0, 9), Version::new(1, 0))]);
    assert!(read_snippet(tmp.path(), "colorterm").unwrap().contains("COLORTERM=truecolor"));
    assert!(read_snippet(tmp.path(), "no-history").unwrap().contains("mine"), "a newer file stays");
    assert_eq!(read_snippet(tmp.path(), "utf8").unwrap(), "# my own utf8\nmine\n", "no version: not touched");
    assert!(update_presets(tmp.path()).unwrap().is_empty(), "now everything is current");
    assert!(cfg.profiles["default"].snippets.contains(&"colorterm".to_string()), "it stays turned on");
}

#[test]
fn a_version_is_two_numbers_with_a_dot_and_compares_by_major_then_minor() {
    assert_eq!("1.0".parse(), Ok(Version::new(1, 0)));
    assert_eq!("12.34".parse(), Ok(Version::new(12, 34)));
    for bad in ["1", "1.0.0", "v1.0", "1.x", ".1", "1.", "", "-1.0", "1. 0", "1,0"] {
        assert!(bad.parse::<Version>().is_err(), "{bad:?}");
    }
    assert!(Version::new(1, 10) > Version::new(1, 9), "not a decimal number");
    assert!(Version::new(2, 0) > Version::new(1, 99));
    assert_eq!(Version::new(1, 2).to_string(), "1.2");
    assert_eq!(parse_meta("a", "---\nversion: 1.2\n---\n").version, Some(Version::new(1, 2)));
    assert_eq!(parse_meta("a", "---\nversion: 1\n---\n").version, None, "a lone number is not a version");
}

#[test]
fn a_preset_with_a_malformed_version_is_left_alone_and_the_same_version_is_not_replaced() {
    let (tmp, _cfg) = setup();
    write_snippet(tmp.path(), "colorterm", "---\nversion: 1\n---\nmine\n").unwrap();
    write_snippet(tmp.path(), "utf8", "---\nversion: 1.0\n---\nmine\n").unwrap();
    assert!(update_presets(tmp.path()).unwrap().is_empty());
    assert!(read_snippet(tmp.path(), "colorterm").unwrap().contains("mine"));
    assert!(read_snippet(tmp.path(), "utf8").unwrap().contains("mine"), "equal is not older");
}

#[test]
fn the_badge_goes_right_before_the_prompt_symbol() {
    if !bash_at_least(3, 0) {
        return;
    }
    let _bash = crate::tests::testutil::bash_lock();
    let run = |ps1: &str| {
        // the hook runs twice, to see that the badge is added once
        let script = format!("__sx_env_badge='[B]'\n{}PS1='{ps1}'\n__sx_badge\n__sx_badge\nprintf '%s' \"$PS1\"", snippets::BADGE_FUNCTION);
        use std::io::Write;
        let mut child = crate::tests::testutil::bash()
            .arg("--norc")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).replace('\r', "")
    };
    // the symbol of the built-in themes, and a multi-line one
    assert_eq!(run(r"\u@\h:\w\$ "), r"\u@\h:\w [B]\$ ");
    assert_eq!(run(r"┌─[\u@\h]\n└─\$ "), r"┌─[\u@\h]\n└─[B]\$ ");
    // color codes right before the symbol stay with it, and an arrow stays before the badge
    assert_eq!(run(r"╭─\u\n╰─\[\e[1m\]\$\[\e[0m\] "), r"╭─\u\n╰─[B]\[\e[1m\]\$\[\e[0m\] ");
    assert_eq!(run(r"╭─\u\n╰─❯ \[\e[1m\]\$ "), r"╭─\u\n╰─❯ [B]\[\e[1m\]\$ ");
    // the symbol alone on its line: no space before the badge, with or without color codes
    assert_eq!(run(r"\u\n\$ "), r"\u\n[B]\$ ");
    assert_eq!(run(r"\u\n\[\e[1m\]\$\[\e[0m\] "), r"\u\n[B]\[\e[1m\]\$\[\e[0m\] ");
    // a real newline, and a plain $ or # at the end
    assert_eq!(run("╭─\\u\n╰─\\$ "), "╭─\\u\n╰─[B]\\$ ");
    assert_eq!(run(r"\u@\h $ "), r"\u@\h [B]$ ");
    assert_eq!(run(r"\u@\h # "), r"\u@\h [B]# ");
    // no symbol: the front
    assert_eq!(run(r"\u@\h> "), r"[B]\u@\h> ");
}

#[test]
fn the_guard_is_sent_only_to_a_host_whose_environment_has_one() {
    let (tmp, mut cfg) = setup();
    cfg.add_env("live", Env { features: vec![FEATURE_GUARD.to_string()], guard: vec!["rm -r*".to_string()], ..Env::new("red", &[]) }).unwrap();
    cfg.add_env("plain", Env::new("blue", &[])).unwrap();
    cfg.set_env("web-1", Some("live"));
    cfg.set_env("web-2", Some("plain"));
    let guarded = build_rc_for_host(tmp.path(), &cfg, "default", "web-1", false);
    assert!(guarded.contains("# --- guard ---\n__sx_guard_patterns=('rm -r*')\n__sx_guard() {"), "{guarded}");
    assert!(guarded.contains("trap __sx_guard DEBUG"), "{guarded}");
    assert!(!build_rc_for_host(tmp.path(), &cfg, "default", "web-2", false).contains("trap __sx_guard"));
    assert!(!build_rc_for_host(tmp.path(), &cfg, "default", "other", false).contains("trap __sx_guard"));
    assert!(!build_rc(tmp.path(), &cfg, "default").contains("trap __sx_guard"));
}

#[test]
fn sx_info_names_snippets_without_their_kind_suffix() {
    let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let block = snippets::info_block("default", None, &snippets::SentSnippets {
        shell: &names(&["20-aliases"]),
        inputrc: &names(&["keys.inputrc"]),
        vim: &names(&["basics.vim", "plugins.vim"]),
        tmux: &names(&["mouse.tmux"]),
    });
    assert!(block.contains("__sx_i_shell='20-aliases'\n__sx_i_inputrc='keys'\n__sx_i_vim='basics, plugins'\n__sx_i_tmux='mouse'\n"), "{block}");
}

#[test]
fn sx_zsh_turns_the_real_ps1_of_an_sx_shell_into_a_prompt_with_no_bash_code_in_it() {
    let Some((out, err)) = run_in_rc("true\n__sx_zsh_ps1 \"$PS1\"; echo\n") else { return };
    assert!(!err.contains("command not found"), "{err}");
    let line = out.lines().find(|l| l.contains("%n@%m: %~")).unwrap_or_else(|| panic!("no zsh title in: {out}"));
    for bad in ["__sx_tc", "printf", "033", "$(", "PWD"] {
        assert!(!line.contains(bad), "{bad} left in the zsh prompt: {line}");
    }
}
