use super::hosts::{COL_ALIAS, COL_ENV, COL_PROFILE, COL_SOURCE, COL_STAR, COL_TARGET, Cols, fuzzy, sort_key_at};
use super::*;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::KeyEventState;

fn host(alias: &str, hostname: &str) -> HostEntry {
    HostEntry {
        alias: alias.into(),
        hostname: Some(hostname.into()),
        user: Some("me".into()),
        port: None,
        source: Source::Config,
        plugin_args: Vec::new(),
        info: Default::default(),
    }
}

fn app() -> (tempfile::TempDir, App) {
    app_with(vec![host("alpha", "10.0.0.1"), host("beta", "10.0.0.2"), host("gamma", "10.0.0.3")])
}

fn app_with(hosts: Vec<HostEntry>) -> (tempfile::TempDir, App) {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, _) = config::ensure_initialized(tmp.path()).unwrap();
    let mut app = App::new(tmp.path().to_path_buf(), cfg, hosts);
    app.ssh_dir = None;
    app.home = None;
    (tmp, app)
}

/// Adds every environment template, as a user who created them in the Envs tab would have.
fn with_envs(app: &mut App) {
    for (name, env) in config::env_templates() {
        app.cfg.add_env(name, env).unwrap();
    }
}

fn ctrl(app: &mut App, c: char) {
    app.on_event(Event::Key(KeyEvent {
        code: KeyCode::Char(c),
        modifiers: KeyModifiers::CONTROL,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }));
}

/// Host aliases in display order.
fn order(app: &App) -> Vec<String> {
    app.visible().iter().map(|&i| app.hosts[i].alias.clone()).collect()
}

/// Clicks the header cell for `key` (x measured from the header's left edge).
fn click_header(app: &mut App, key: SortKey) {
    let head = app.hits.hosts_head;
    let x = match key {
        SortKey::Smart => 0,
        SortKey::Host => COL_STAR + 1,
        SortKey::Target => COL_STAR + COL_ALIAS + 1,
        SortKey::Profile => COL_STAR + COL_ALIAS + COL_TARGET + 1,
        SortKey::Env => COL_STAR + COL_ALIAS + COL_TARGET + COL_PROFILE + 1,
        SortKey::Source => COL_STAR + COL_ALIAS + COL_TARGET + COL_PROFILE + COL_ENV + 1,
        SortKey::LastUsed => COL_STAR + COL_ALIAS + COL_TARGET + COL_PROFILE + COL_ENV + COL_SOURCE + 1,
    };
    click(app, head.x + x, head.y);
}

fn sortable() -> (tempfile::TempDir, App) {
    // by host: amy, Bob, zed   by target: zed, Bob, amy
    app_with(vec![host("zed", "10.0.0.1"), host("amy", "10.0.0.9"), host("Bob", "10.0.0.5")])
}

fn render(app: &mut App) -> String {
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let buf = term.backend().buffer().clone();
    (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn key(app: &mut App, code: KeyCode) {
    app.on_event(Event::Key(KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }));
}

/// The screen with every run of spaces made one, to compare text that is padded into columns.
fn squash(screen: &str) -> String {
    screen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An app whose `~/.ssh` holds two private keys and some files that are not.
fn app_with_keys() -> (tempfile::TempDir, tempfile::TempDir, App) {
    let (t, mut a) = app();
    let ssh = tempfile::tempdir().unwrap();
    let w = |n: &str, c: &str| std::fs::write(ssh.path().join(n), c).unwrap();
    w("id_ed25519", "-----BEGIN OPENSSH PRIVATE KEY-----
");
    w("id_ed25519.pub", "ssh-ed25519 AAAA");
    w("work_key", "-----BEGIN RSA PRIVATE KEY-----
");
    w("legacy", "binary");
    w("legacy.pub", "ssh-rsa AAAA");
    w("config", "Host *");
    w("known_hosts", "x");
    a.ssh_dir = Some(ssh.path().to_path_buf());
    (t, ssh, a)
}

#[test]
fn ctrl_k_lists_the_private_keys_and_enter_takes_one() {
    let (_t, _s, mut a) = app_with_keys();
    ctrl(&mut a, 'o');
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down); // focus the identity field
    ctrl(&mut a, 'k');
    let screen = render(&mut a);
    for k in ["~/.ssh/id_ed25519", "~/.ssh/legacy", "~/.ssh/work_key"] {
        assert!(screen.contains(k), "missing {k}
{screen}");
    }
    for k in ["known_hosts", ".pub
", "~/.ssh/config"] {
        assert!(!screen.contains(k), "unexpected {k}
{screen}");
    }
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.identity_value().as_deref(), Some("~/.ssh/legacy"));
    assert!(!render(&mut a).contains("work_key"), "list should be closed");
}

#[test]
fn typing_narrows_the_key_list_and_esc_closes_only_the_list() {
    let (_t, _s, mut a) = app_with_keys();
    ctrl(&mut a, 'o');
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down); // focus the identity field
    typed(&mut a, "wor");
    ctrl(&mut a, 'k');
    let screen = render(&mut a);
    assert!(screen.contains("work_key") && !screen.contains("~/.ssh/legacy"), "{screen}");
    key(&mut a, KeyCode::Esc);
    assert!(matches!(a.mode, Mode::HostForm(_)), "Esc closed the whole form");
    assert_eq!(a.identity_value().as_deref(), Some("wor"));
    // With the list closed, Esc leaves the form as before.
    key(&mut a, KeyCode::Esc);
    key(&mut a, KeyCode::Char('y'));
    assert!(matches!(a.mode, Mode::Normal));
}

#[test]
fn clicking_a_key_in_the_list_takes_it() {
    let (_t, _s, mut a) = app_with_keys();
    ctrl(&mut a, 'o');
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down); // focus the identity field
    ctrl(&mut a, 'k');
    render(&mut a);
    let (r, name) = a.hits.form_keylist[2].clone();
    click(&mut a, r.x + 1, r.y);
    assert_eq!(a.identity_value(), Some(name));
}

#[test]
fn ctrl_k_without_keys_says_so() {
    let (_t, mut a) = app();
    ctrl(&mut a, 'o');
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down); // focus the identity field
    ctrl(&mut a, 'k');
    assert!(matches!(&a.status, Some((m, true)) if m.contains("no private keys")), "{:?}", a.status);
}

#[test]
fn the_key_list_belongs_to_the_identity_field() {
    let (_t, _s, mut a) = app_with_keys();
    ctrl(&mut a, 'o');
    assert!(!render(&mut a).contains("^K"), "hint shown on the user field");
    ctrl(&mut a, 'k');
    assert!(a.hits.form_keylist.is_empty() && !render(&mut a).contains("work_key"), "^K worked on the user field");
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down);
    assert!(squash(&render(&mut a)).contains("^K pick key file"));
    key(&mut a, KeyCode::Down); // on to the jump host: the same key picks a host
    assert!(squash(&render(&mut a)).contains("^K pick jump host"));
    key(&mut a, KeyCode::Down); // the extra args have no list: the hint goes away again
    assert!(!render(&mut a).contains("^K"));
}

#[test]
fn ctrl_k_on_the_jump_host_lists_the_other_hosts_and_enter_takes_one() {
    let (_t, mut a) = app();
    ctrl(&mut a, 'o'); // the options of the first host
    let host = a.selected_host().map(|i| a.hosts[i].alias.clone()).unwrap();
    for _ in 0..3 {
        key(&mut a, KeyCode::Down); // focus the jump host field
    }
    ctrl(&mut a, 'k');
    let screen = render(&mut a);
    assert!(!a.hits.form_keylist.is_empty(), "{screen}");
    assert!(a.hits.form_keylist.iter().all(|(_, n)| *n != host), "the host itself is offered");
    let (_, first) = a.hits.form_keylist[0].clone();
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.jump_value(), Some(first));
    assert!(a.identity_value().is_some_and(|v| v.is_empty()), "the identity field changed");
}

#[test]
fn typing_narrows_the_jump_host_list() {
    let (_t, mut a) = app();
    ctrl(&mut a, 'o');
    for _ in 0..3 {
        key(&mut a, KeyCode::Down);
    }
    typed(&mut a, "zzz");
    ctrl(&mut a, 'k');
    assert!(matches!(&a.status, Some((m, true)) if m.contains("no host matches")), "{:?}", a.status);
}

#[test]
fn the_hints_do_not_move_when_the_key_hint_appears() {
    let (_t, _s, mut a) = app_with_keys();
    ctrl(&mut a, 'o');
    let col = |screen: &str| screen.lines().find(|l| l.contains("delete")).and_then(|l| l.find("^D"));
    let before = col(&render(&mut a));
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down);
    let on_identity = render(&mut a);
    assert!(on_identity.contains("^K"));
    assert!(before.is_some() && col(&on_identity) == before, "^D moved: {before:?} -> {:?}", col(&on_identity));
}

#[test]
fn the_cursor_follows_a_host_that_moves_after_a_connection() {
    let (_t, mut a) = app();
    a.cfg.sort = SortKey::LastUsed;
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down); // gamma, the last row
    let alias = |a: &App| a.selected_host().map(|i| a.hosts[i].alias.clone());
    assert_eq!(alias(&a).as_deref(), Some("gamma"));
    a.note_connected("gamma");
    assert_eq!(a.visible().first().map(|&i| a.hosts[i].alias.as_str()), Some("gamma"), "gamma should be on top");
    assert_eq!(alias(&a).as_deref(), Some("gamma"));
    assert_eq!(a.host_state.selected(), Some(0));
}

#[test]
fn columns_grow_with_long_names_when_the_terminal_is_wide() {
    let long = "a-very-long-host-name-for-a-production-database-server";
    let (_t, mut a) = app_with(vec![host(long, "10.0.0.1"), host("beta", "10.0.0.2")]);
    let mut term = Terminal::new(TestBackend::new(200, 30)).unwrap();
    term.draw(|f| a.draw(f)).unwrap();
    let buf = term.backend().buffer().clone();
    let screen: String = (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(screen.contains(long), "wide terminal should show the whole name\n{screen}");
    assert!(a.hits.cols.alias > COL_ALIAS && a.hits.cols.alias >= long.len() as u16);
    // At 110 columns only the spare room is shared, so the name is cut but the host column still grows.
    let (_t2, mut b) = app_with(vec![host(long, "10.0.0.1")]);
    render(&mut b);
    assert!(b.hits.cols.alias > COL_ALIAS && b.hits.cols.alias < long.len() as u16);
    // Nothing is taken from the narrow terminal: it keeps the smallest widths.
    assert_eq!(Cols::fit(60, [60, 60, 60]), Cols::default());
}

#[test]
fn spare_width_is_shared_in_proportion_to_what_each_column_lacks() {
    let min = Cols::default();
    // Room for 15 more characters only: the host column lacks 20, the target 10, the profile nothing.
    let width = COL_STAR + COL_ENV + COL_SOURCE + 12 + min.alias + min.target + min.profile + 15;
    let c = Cols::fit(width, [min.alias + 20, min.target + 10, 0]);
    assert!(c.alias > min.alias && c.target > min.target && c.profile == min.profile, "{c:?}");
    assert!(c.alias + c.target + c.profile <= min.alias + min.target + min.profile + 15);
    assert!(c.alias - min.alias > c.target - min.target);
    // Plenty of room: every column fits its longest entry, and no more.
    let c = Cols::fit(300, [min.alias + 20, min.target + 10, 0]);
    assert_eq!((c.alias, c.target, c.profile), (min.alias + 20, min.target + 10, min.profile));
}

#[test]
fn title_shows_the_version() {
    let (_t, mut a) = app();
    let screen = render(&mut a);
    assert!(screen.contains(&format!(" sx {} ", env!("CARGO_PKG_VERSION"))), "{screen}");
}

fn typed(app: &mut App, s: &str) {
    s.chars().for_each(|c| key(app, KeyCode::Char(c)));
}

fn click(app: &mut App, x: u16, y: u16) {
    app.on_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    }));
}

fn wheel(app: &mut App, x: u16, y: u16, up: bool) {
    app.on_event(Event::Mouse(MouseEvent {
        kind: if up { MouseEventKind::ScrollUp } else { MouseEventKind::ScrollDown },
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    }));
}

#[test]
fn hosts_tab_lists_hosts_and_columns() {
    let (_t, mut app) = app();
    let screen = render(&mut app);
    for s in ["Hosts", "Snippets", "Profiles", "alpha", "me@10.0.0.2", "default", "3 hosts"] {
        assert!(screen.contains(s), "missing {s:?}\n{screen}");
    }
}

#[test]
fn search_filters_and_enter_connects() {
    let (_t, mut app) = app();
    typed(&mut app, "bet");
    render(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(vec!["beta".to_string()]));
    app.pending_connect = None;
    app.set_filter("beta");
    render(&mut app);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(vec!["beta".to_string()]), "a name typed in full is picked");
    app.pending_connect = None;
    app.set_filter("bet");
    app.host_picked = false;
    render(&mut app);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(vec!["bet".to_string()]), "part of a name connects to the text");
}

#[test]
fn no_match_connects_to_typed_args() {
    let (_t, mut app) = app();
    typed(&mut app, "-p 2200 me@new.host");
    render(&mut app);
    assert!(render(&mut app).contains("No match"));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(vec!["-p".into(), "2200".into(), "me@new.host".into()]));
}

#[test]
fn click_selects_double_click_connects() {
    let (_t, mut app) = app();
    render(&mut app);
    let list = app.hits.hosts_list;
    let x = list.x + COL_STAR + 3; // on the host column
    click(&mut app, x, list.y + 1);
    assert_eq!(app.host_state.selected(), Some(1));
    assert!(app.pending_connect.is_none());
    click(&mut app, x, list.y + 1);
    assert_eq!(app.pending_connect, Some(vec!["beta".to_string()]));
}

#[test]
fn click_star_toggles_favorite_and_sorts_first() {
    let (_t, mut app) = app();
    render(&mut app);
    let list = app.hits.hosts_list;
    click(&mut app, list.x, list.y + 2); // star column of gamma
    assert!(app.cfg.hosts["gamma"].favorite);
    let screen = render(&mut app);
    assert!(screen.contains('★'));
    assert_eq!(app.hosts[app.visible()[0]].alias, "gamma");
}

#[test]
fn click_profile_column_and_ctrl_p_cycle_profile() {
    let (_t, mut app) = app();
    app.cfg.add_profile("work").unwrap();
    render(&mut app);
    let list = app.hits.hosts_list;
    click(&mut app, list.x + COL_STAR + COL_ALIAS + COL_TARGET + 1, list.y);
    assert_eq!(app.cfg.profile_for("alpha"), Some("work"));
    key(&mut app, KeyCode::Right); // an arrow key must not change the profile
    key(&mut app, KeyCode::Left);
    assert_eq!(app.cfg.profile_for("alpha"), Some("work"));
    ctrl(&mut app, 'p'); // work -> off
    assert_eq!(app.cfg.profile_for("alpha"), None);
    assert!(render(&mut app).contains("off"));
    // persisted
    assert_eq!(Config::load(&app.dir).unwrap().profile_for("alpha"), None);
}

#[test]
fn wheel_moves_selection() {
    let (_t, mut app) = app();
    render(&mut app);
    wheel(&mut app, 5, 10, false);
    wheel(&mut app, 5, 10, false);
    assert_eq!(app.host_state.selected(), Some(2));
    wheel(&mut app, 5, 10, true);
    assert_eq!(app.host_state.selected(), Some(1));
}

#[test]
fn invert_scroll_reverses_the_wheel_and_is_saved() {
    let (_t, mut app) = app();
    app.cfg.invert_scroll = true;
    app.cfg.save(&app.dir).unwrap();
    render(&mut app);
    wheel(&mut app, 5, 10, true); // up now moves the selection down
    wheel(&mut app, 5, 10, true);
    assert_eq!(app.host_state.selected(), Some(2));
    wheel(&mut app, 5, 10, false);
    assert_eq!(app.host_state.selected(), Some(1));
    assert!(Config::load(&app.dir).unwrap().invert_scroll);
}

#[test]
fn clicking_tabs_switches_screens() {
    let (_t, mut app) = app();
    render(&mut app);
    let r = app.hits.tabs[1];
    click(&mut app, r.x + 1, r.y);
    assert_eq!(app.tab, Tab::Snippets);
    let screen = render(&mut app);
    assert!(screen.contains("20-aliases.sh"), "{screen}");
    let r = app.hits.tabs[2];
    click(&mut app, r.x + 1, r.y);
    assert_eq!(app.tab, Tab::Profiles);
    let screen = render(&mut app);
    assert!(screen.contains("Payload") && screen.contains("Prompt"), "{screen}");
}

#[test]
fn tab_key_cycles_tabs() {
    let (_t, mut app) = app();
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Profiles);
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Envs);
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Plugins);
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Settings);
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Hosts);
    key(&mut app, KeyCode::BackTab);
    assert_eq!(app.tab, Tab::Settings);
}

#[test]
fn the_settings_tab_is_at_the_far_right_of_the_bar() {
    let (_t, mut app) = app();
    let screen = render(&mut app);
    let bar = screen.lines().nth(1).unwrap();
    assert!(bar.trim_end().trim_end_matches('│').trim_end().ends_with("⚙"), "{bar}");
    let r = app.hits.tabs[5];
    assert_eq!(r.x + r.width, 109, "the last tab ends at the border");
    click(&mut app, r.x + 1, r.y);
    assert_eq!(app.tab, Tab::Settings);
}

#[test]
fn the_settings_page_changes_the_global_options_and_saves_them() {
    let (t, mut app) = app();
    app.switch_tab(Tab::Settings);
    let screen = render(&mut app);
    assert!(screen.contains("Invert the mouse wheel") && screen.contains("Keep-alive"), "{screen}");
    assert!(!app.cfg.invert_scroll && app.cfg.keep_alive == 0);
    key(&mut app, KeyCode::Char(' '));
    assert!(app.cfg.invert_scroll, "Space turns the wheel setting on");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Right);
    assert_eq!(app.cfg.keep_alive, 30);
    key(&mut app, KeyCode::Left);
    assert_eq!(app.cfg.keep_alive, 15);
    assert!(render(&mut app).contains("15 s"));
    let saved = config::Config::load(t.path()).unwrap();
    assert!(saved.invert_scroll && saved.keep_alive == 15, "the page saves at once");
    key(&mut app, KeyCode::Left);
    assert_eq!(app.cfg.keep_alive, 0);
    key(&mut app, KeyCode::Down);
    assert!(render(&mut app).contains("Ask to reconnect after") && render(&mut app).contains("30 s"));
    key(&mut app, KeyCode::Right);
    assert_eq!(app.cfg.reconnect_after, 60);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    assert_eq!(app.cfg.reconnect_after, 0);
    assert!(render(&mut app).contains("never"));
    let saved = config::Config::load(t.path()).unwrap();
    assert_eq!(saved.reconnect_after, 0, "0 is kept, it is not the default");
}

#[test]
fn esc_in_the_editor_asks_what_to_do_with_the_changes() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    key(&mut app, KeyCode::Enter); // focus editor on 20-aliases
    assert!(app.editor_focus);
    typed(&mut app, "alias zz='ls'");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Confirm(Pending::Unsaved(_))), "asks first");
    assert!(app.editor_focus && app.editor.dirty);
    assert!(render(&mut app).contains("has unsaved changes. Save? (y/n)"));
    let saved = config::read_snippet(&app.dir, "20-aliases").unwrap();
    assert!(!saved.contains("alias zz"), "nothing is saved before the answer");

    // a key that is not an answer leaves the question open and makes it blink
    assert!(app.flash.is_none());
    key(&mut app, KeyCode::Char('x'));
    assert!(matches!(app.mode, Mode::Confirm(Pending::Unsaved(_))) && app.flash.is_some());
    assert!(!app.editor.text().contains('x'), "the key was not typed");
    let backend = ratatui::backend::TestBackend::new(110, 30);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    assert!(term.backend().buffer()[(1, 28)].modifier.contains(Modifier::REVERSED), "the question blinks");
    app.flash = Some(Instant::now() - Duration::from_secs(1));
    term.draw(|f| app.draw(f)).unwrap();
    assert!(!term.backend().buffer()[(1, 28)].modifier.contains(Modifier::REVERSED), "and stops");
    assert!(render(&mut app).contains("Save? (y/n)"));

    // a click blinks it too and does nothing else
    app.flash = None;
    let tab = app.hits.tabs[0];
    click(&mut app, tab.x, tab.y);
    assert!(app.flash.is_some() && matches!(app.mode, Mode::Confirm(Pending::Unsaved(_))));
    assert_eq!(app.tab, Tab::Snippets);
    app.flash = None;
    mouse(&mut app, MouseEventKind::Moved, tab.x, tab.y);
    assert!(app.flash.is_none(), "only a button press blinks");

    // Ctrl-C does not quit, it blinks the question
    app.flash = None;
    ctrl(&mut app, 'c');
    assert!(!app.quit && app.flash.is_some());
    assert!(matches!(app.mode, Mode::Confirm(Pending::Unsaved(_))));
    assert!(app.editor.dirty, "nothing was saved");

    // Esc keeps editing
    key(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Normal) && app.editor_focus && app.editor.dirty);

    // `n` drops the changes and goes back to the list
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('n'));
    assert!(!app.editor_focus && !app.editor.dirty);
    assert!(!app.editor.text().contains("alias zz"));
    assert!(!config::read_snippet(&app.dir, "20-aliases").unwrap().contains("alias zz"));

    // `y` saves and goes back to the list
    key(&mut app, KeyCode::Enter);
    typed(&mut app, "alias zz='ls'");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('y'));
    assert!(!app.editor_focus);
    let saved = config::read_snippet(&app.dir, "20-aliases").unwrap();
    assert!(saved.starts_with("alias zz='ls'\n"), "{saved}");
}

#[test]
fn leaving_a_modified_snippet_by_the_list_a_tab_or_esc_asks_first() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    let first = app.selected_snippet().unwrap();
    key(&mut app, KeyCode::Enter);
    typed(&mut app, "# kept
");
    key(&mut app, KeyCode::Enter);

    // a click on another snippet in the list
    let list = app.hits.snip_list;
    click(&mut app, list.x + 1, list.y + 1);
    assert!(matches!(app.mode, Mode::Confirm(Pending::Unsaved(After::Snippet(1)))));
    assert_eq!(app.selected_snippet().as_deref(), Some(first.as_str()), "still on the same one");
    key(&mut app, KeyCode::Char('y'));
    assert_ne!(app.selected_snippet().as_deref(), Some(first.as_str()));
    assert!(config::read_snippet(&app.dir, &first).unwrap().contains("# kept"));

    // a click on another tab
    key(&mut app, KeyCode::Enter);
    typed(&mut app, "# dropped
");
    key(&mut app, KeyCode::Enter);
    let tab = app.hits.tabs[0];
    click(&mut app, tab.x, tab.y);
    assert!(matches!(app.mode, Mode::Confirm(Pending::Unsaved(After::Tab(Tab::Hosts)))));
    key(&mut app, KeyCode::Char('n'));
    assert_eq!(app.tab, Tab::Hosts);
    let second = app.snippets[app.snip_state.selected().unwrap()].clone();
    assert!(!config::read_snippet(&app.dir, &second).unwrap().contains("# dropped"));

    // Esc in the list with changes pending quits only after the answer
    app.switch_tab(Tab::Snippets);
    key(&mut app, KeyCode::Enter);
    typed(&mut app, "x");
    app.editor_focus = false;
    key(&mut app, KeyCode::Esc);
    assert!(!app.quit && matches!(app.mode, Mode::Confirm(Pending::Unsaved(After::Quit))));
    key(&mut app, KeyCode::Char('n'));
    assert!(app.quit);
}

#[test]
fn a_click_at_a_delete_question_blinks_it_and_changes_nothing() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    ctrl(&mut app, 'd');
    assert!(matches!(app.mode, Mode::Confirm(Pending::Snippet(_))));
    assert!(app.flash.is_none());
    let tab = app.hits.tabs[0];
    click(&mut app, tab.x, tab.y);
    assert!(app.flash.is_some());
    assert!(matches!(app.mode, Mode::Confirm(Pending::Snippet(_))));
    assert_eq!(app.tab, Tab::Snippets);
}

#[test]
fn a_status_message_disappears_after_a_few_seconds() {
    let (_t, mut app) = app();
    app.say("saved x");
    assert!(render(&mut app).contains("saved x"));
    app.status_at = Some(Instant::now() - Duration::from_secs(10));
    assert!(!render(&mut app).contains("saved x"));
    app.fail("cannot save x");
    assert!(render(&mut app).contains("cannot save x"), "a new message shows again");
}

#[test]
fn clicking_in_editor_focuses_and_places_cursor() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    let ed = app.hits.editor;
    click(&mut app, ed.x + 4, ed.y + 1); // the description line of the front matter
    assert!(app.editor_focus);
    assert_eq!((app.editor.row, app.editor.col), (1, 4));
}

fn ctrl_code(app: &mut App, code: KeyCode) {
    app.on_event(Event::Key(KeyEvent {
        code,
        modifiers: KeyModifiers::CONTROL,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }));
}

fn shift(app: &mut App, code: KeyCode) {
    app.on_event(Event::Key(KeyEvent {
        code,
        modifiers: KeyModifiers::SHIFT,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }));
}

#[test]
fn shift_arrows_select_in_the_editor_and_typing_replaces_the_selection() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    key(&mut app, KeyCode::Enter);
    app.editor = crate::editor::Editor::from_text("hello world");
    for _ in 0..5 {
        shift(&mut app, KeyCode::Right);
    }
    assert_eq!(app.editor.selection(), Some(((0, 0), (0, 5))));
    typed(&mut app, "bye");
    assert_eq!(app.editor.lines[0], "bye world");
    shift(&mut app, KeyCode::End);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.editor.lines[0], "bye");
}

#[test]
fn ctrl_a_selects_everything_and_it_shows_in_reverse() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    key(&mut app, KeyCode::Enter);
    app.editor = crate::editor::Editor::from_text("abc
def");
    ctrl(&mut app, 'a');
    let ed = app.hits.editor;
    let backend = ratatui::backend::TestBackend::new(110, 30);
    let mut term = ratatui::Terminal::new(backend).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let buf = term.backend().buffer();
    let reversed = |x: u16, y: u16| buf[(x, y)].modifier.contains(Modifier::REVERSED);
    assert!(reversed(ed.x, ed.y) && reversed(ed.x + 2, ed.y), "first line selected");
    assert!(reversed(ed.x + 2, ed.y + 1), "second line selected");
    assert!(!reversed(ed.x + 3, ed.y + 1), "text after the selection");
    key(&mut app, KeyCode::Left);
    term.draw(|f| app.draw(f)).unwrap();
    assert!(!term.backend().buffer()[(ed.x, ed.y)].modifier.contains(Modifier::REVERSED));
}

#[test]
fn dragging_in_the_editor_selects_text() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    key(&mut app, KeyCode::Enter);
    app.editor = crate::editor::Editor::from_text("abcdef
ghijkl");
    render(&mut app);
    let ed = app.hits.editor;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), ed.x + 1, ed.y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), ed.x + 3, ed.y + 1);
    assert_eq!(app.editor.selection(), Some(((0, 1), (1, 3))));
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), ed.x + 200, ed.y + 100);
    assert_eq!(app.editor.selection(), Some(((0, 1), (1, 6))));
}

#[test]
fn the_search_box_selects_like_the_editor() {
    let (_t, mut app) = app();
    typed(&mut app, "web-prod");
    for _ in 0..4 {
        shift(&mut app, KeyCode::Left);
    }
    assert_eq!(app.filter.selection(), Some(((0, 4), (0, 8))));
    typed(&mut app, "x");
    assert_eq!(app.filter_text(), "web-x");
    ctrl(&mut app, 'a');
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.filter_text(), "");
    typed(&mut app, "abc");
    shift(&mut app, KeyCode::Home);
    assert_eq!(app.filter.selection(), Some(((0, 0), (0, 3))));
    key(&mut app, KeyCode::Left);
    assert_eq!(app.filter.selection(), None);
}

#[test]
fn dragging_in_the_search_box_selects_its_text() {
    let (_t, mut app) = app();
    typed(&mut app, "abcdef");
    render(&mut app);
    let s = app.hits.search;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), s.x + 3 + 1, s.y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), s.x + 3 + 4, s.y + 5);
    assert_eq!(app.filter.selection(), Some(((0, 1), (0, 4))));
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), s.x + 3 + 4, s.y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), s.x + 3 + 5, s.y);
    assert_eq!(app.filter.selection(), Some(((0, 1), (0, 4))), "a drag that did not start in the box does nothing");
}

#[test]
fn an_environment_text_row_selects_and_typing_replaces() {
    let (_t, mut app) = app();
    open_envs(&mut app);
    ctrl(&mut app, 'n');
    typed(&mut app, "qa");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter);
    typed(&mut app, "Quality");
    for _ in 0..3 {
        shift(&mut app, KeyCode::Left);
    }
    typed(&mut app, "ty");
    assert_eq!(app.cfg.envs["qa"].label, "Qualty");
    ctrl(&mut app, 'a');
    typed(&mut app, "Z");
    assert_eq!(app.cfg.envs["qa"].label, "Z");
    typed(&mut app, "abcdefghijklmnopqrstuvwxyz");
    assert_eq!(app.cfg.envs["qa"].label.chars().count(), config::MAX_LABEL);
    ctrl(&mut app, 'a');
    typed(&mut app, "Q");
    assert_eq!(app.cfg.envs["qa"].label, "Q", "a selection makes room for the typed character");
}

/// The row of the profile in the options form.
const PROFILE_ROW: usize = 4;

fn form_text(app: &App, i: usize) -> String {
    match &app.mode {
        Mode::HostForm(form) => form.field(i).lines[0].clone(),
        _ => panic!("the options form is not open"),
    }
}

#[test]
fn the_options_form_edits_text_like_the_other_boxes() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    key(&mut app, KeyCode::Backspace); // the user field holds `me`
    key(&mut app, KeyCode::Backspace);
    typed(&mut app, "root");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    typed(&mut app, "X");
    assert_eq!(form_text(&app, 0), "roXot", "the cursor moves inside the text");
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Delete);
    assert_eq!(form_text(&app, 0), "oXot");
    key(&mut app, KeyCode::End);
    shift(&mut app, KeyCode::Left);
    shift(&mut app, KeyCode::Left);
    typed(&mut app, "ab");
    assert_eq!(form_text(&app, 0), "oXab", "typing replaces the selection");
    ctrl(&mut app, 'a');
    key(&mut app, KeyCode::Backspace);
    assert_eq!(form_text(&app, 0), "");
}

#[test]
fn the_options_form_port_takes_digits_only_and_ctrl_arrows_switch_the_options() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    new_options(&mut app, "other");
    assert_eq!(app.current_options_name().as_deref(), Some("other"));
    ctrl_code(&mut app, KeyCode::Left);
    assert_eq!(app.current_options_name(), None, "Ctrl-Left switches the options");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "2a2b");
    assert_eq!(form_text(&app, 1), "22");
    key(&mut app, KeyCode::Left);
    assert_eq!(app.current_options_name(), None, "Left only moves the cursor");
}

#[test]
fn clicking_and_dragging_in_an_options_field_place_the_cursor_and_select() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    render(&mut app);
    let fields = app.hits.form_fields;
    let text_x = fields.x + 1 + 16;
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab); // identity file
    ctrl(&mut app, 'a');
    typed(&mut app, "abcdef");
    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), text_x + 1, fields.y + 2);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), text_x + 4, fields.y + 5);
    match &app.mode {
        Mode::HostForm(form) => assert_eq!(form.field(2).selection(), Some(((0, 1), (0, 4)))),
        _ => panic!("the form closed"),
    }
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), text_x + 4, fields.y + 2);
    typed(&mut app, "Z");
    assert_eq!(form_text(&app, 2), "aZef");
}

#[test]
fn the_name_of_new_options_is_edited_like_other_text() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    ctrl(&mut app, 'n');
    typed(&mut app, "abc");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Backspace);
    typed(&mut app, "X");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.current_options_name().as_deref(), Some("aXc"));
}

#[test]
fn ctrl_z_and_ctrl_y_undo_and_redo_in_every_text_box() {
    let (_t, mut app) = app();
    // the search box, and the list follows the text
    typed(&mut app, "web");
    ctrl(&mut app, 'z');
    assert_eq!(app.filter_text(), "");
    ctrl(&mut app, 'y');
    assert_eq!(app.filter_text(), "web");
    // the snippet editor
    app.switch_tab(Tab::Snippets);
    render(&mut app);
    key(&mut app, KeyCode::Enter);
    app.editor = crate::editor::Editor::from_text("one");
    key(&mut app, KeyCode::End);
    typed(&mut app, " two");
    ctrl(&mut app, 'z');
    assert_eq!(app.editor.lines[0], "one");
    assert!(app.editor.dirty);
    ctrl(&mut app, 'y');
    assert_eq!(app.editor.lines[0], "one two");
    // a text row of an environment is saved as it is undone
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('n'));
    open_envs(&mut app);
    ctrl(&mut app, 'n');
    typed(&mut app, "qa");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter);
    typed(&mut app, "Quality");
    assert_eq!(app.cfg.envs["qa"].label, "Quality");
    ctrl(&mut app, 'z');
    assert_eq!(app.cfg.envs["qa"].label, "");
    ctrl(&mut app, 'y');
    assert_eq!(app.cfg.envs["qa"].label, "Quality");
}

#[test]
fn the_options_form_undoes_a_field() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "22");
    ctrl(&mut app, 'z');
    assert_eq!(form_text(&app, 1), "");
    ctrl(&mut app, 'y');
    assert_eq!(form_text(&app, 1), "22");
}

#[test]
fn new_snippet_flow_and_validation() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    ctrl(&mut app, 'n');
    typed(&mut app, "30-git");
    key(&mut app, KeyCode::Enter);
    assert!(app.snippets.contains(&"30-git".to_string()));
    assert_eq!(app.editor_name.as_deref(), Some("30-git"));
    key(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'n');
    typed(&mut app, "bad name");
    key(&mut app, KeyCode::Enter);
    assert!(app.status.as_ref().is_some_and(|s| s.1), "{:?}", app.status);
}

#[test]
fn delete_snippet_needs_confirmation_and_cleans_profiles() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    ctrl(&mut app, 'd');
    key(&mut app, KeyCode::Char('n')); // cancel
    assert_eq!(app.snippets, ["20-aliases", "cmd-colors", "colorterm", "completion-colors.inputrc", "dir-keys", "history-search.inputrc", "keys-fix.inputrc", "man-colors", "menu-complete.inputrc", "no-bell.inputrc", "no-history", "sudo-esc.inputrc", "utf8", "vim-basic.vim", "vim-dark.vim", "vim-indent-2.vim", "vim-indent-4.vim", "vim-indent-tabs.vim", "vim-keys.vim", "vim-mouse.vim", "vim-no-traces.vim", "vim-recommended.vim"]);
    ctrl(&mut app, 'd');
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(app.snippets, ["cmd-colors", "colorterm", "completion-colors.inputrc", "dir-keys", "history-search.inputrc", "keys-fix.inputrc", "man-colors", "menu-complete.inputrc", "no-bell.inputrc", "no-history", "sudo-esc.inputrc", "utf8", "vim-basic.vim", "vim-dark.vim", "vim-indent-2.vim", "vim-indent-4.vim", "vim-indent-tabs.vim", "vim-keys.vim", "vim-mouse.vim", "vim-no-traces.vim", "vim-recommended.vim"]);
    assert!(app.cfg.profiles["default"].snippets.is_empty());
}

#[test]
fn duplicate_snippet_prompts_with_a_copy_name_and_copies_the_text() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    ctrl(&mut app, 'y');
    assert!(matches!(&app.mode, Mode::Input(InputKind::DuplicateSnippet(f), b) if f == "20-aliases" && b == "20-aliases-copy"));
    assert!(render(&mut app).contains("copy of snippet 20-aliases as: 20-aliases-copy"));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.snippets, ["20-aliases", "20-aliases-copy", "cmd-colors", "colorterm", "completion-colors.inputrc", "dir-keys", "history-search.inputrc", "keys-fix.inputrc", "man-colors", "menu-complete.inputrc", "no-bell.inputrc", "no-history", "sudo-esc.inputrc", "utf8", "vim-basic.vim", "vim-dark.vim", "vim-indent-2.vim", "vim-indent-4.vim", "vim-indent-tabs.vim", "vim-keys.vim", "vim-mouse.vim", "vim-no-traces.vim", "vim-recommended.vim"]);
    assert_eq!(app.editor_name.as_deref(), Some("20-aliases-copy"));
    assert_eq!(
        config::read_snippet(&app.dir, "20-aliases-copy").unwrap(),
        config::read_snippet(&app.dir, "20-aliases").unwrap()
    );
    // not added to any profile automatically
    assert_eq!(app.cfg.profiles["default"].snippets, ["20-aliases"]);
}

#[test]
fn duplicate_snippet_name_can_be_edited_and_copies_unsaved_edits() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    key(&mut app, KeyCode::Enter); // edit
    typed(&mut app, "# edited\n");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('y')); // save, back to the list
    ctrl(&mut app, 'y');
    for _ in 0.."-copy".len() {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "-v2");
    key(&mut app, KeyCode::Enter);
    let copy = config::read_snippet(&app.dir, "20-aliases-v2").unwrap();
    assert!(copy.contains("# edited"), "{copy}");
}

#[test]
fn duplicate_snippet_rejects_existing_or_invalid_names_and_can_be_cancelled() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    ctrl(&mut app, 'y');
    for _ in 0.."-copy".len() {
        key(&mut app, KeyCode::Backspace);
    }
    key(&mut app, KeyCode::Enter); // same name as the source
    assert!(app.status.as_ref().is_some_and(|s| s.1), "{:?}", app.status);
    ctrl(&mut app, 'y');
    typed(&mut app, " bad");
    key(&mut app, KeyCode::Enter);
    assert!(app.status.as_ref().is_some_and(|s| s.1), "{:?}", app.status);
    ctrl(&mut app, 'y');
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.snippets, ["20-aliases", "cmd-colors", "colorterm", "completion-colors.inputrc", "dir-keys", "history-search.inputrc", "keys-fix.inputrc", "man-colors", "menu-complete.inputrc", "no-bell.inputrc", "no-history", "sudo-esc.inputrc", "utf8", "vim-basic.vim", "vim-dark.vim", "vim-indent-2.vim", "vim-indent-4.vim", "vim-indent-tabs.vim", "vim-keys.vim", "vim-mouse.vim", "vim-no-traces.vim", "vim-recommended.vim"]);
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn duplicate_profile_copies_snippets_and_prompt_and_selects_the_copy() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    ctrl(&mut app, 'y');
    assert!(matches!(&app.mode, Mode::Input(InputKind::DuplicateProfile(f), b) if f == "default" && b == "default-copy"));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.cfg.profiles["default-copy"], app.cfg.profiles["default"]);
    assert_eq!(app.selected_profile().as_deref(), Some("default-copy"));
    assert_eq!(app.cfg.default_profile, "default"); // the copy is not made default
    assert_eq!(Config::load(&app.dir).unwrap(), app.cfg);
    let screen = render(&mut app);
    assert!(screen.contains("Payload") && screen.contains("(•) [x] fino"), "{screen}");
}

#[test]
fn duplicate_profile_rejects_existing_name() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    ctrl(&mut app, 'y');
    for _ in 0.."-copy".len() {
        key(&mut app, KeyCode::Backspace);
    }
    key(&mut app, KeyCode::Enter);
    assert!(app.status.as_ref().is_some_and(|s| s.1), "{:?}", app.status);
    assert_eq!(app.cfg.profiles.len(), 1);
}

#[test]
fn copy_key_does_nothing_while_typing_in_the_editor_or_picker() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    key(&mut app, KeyCode::Enter); // editor focus
    key(&mut app, KeyCode::Char('c'));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.editor.text().starts_with('c'));
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right); // prompt picker focus
    key(&mut app, KeyCode::Char('c'));
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn snippets_tab_has_no_prompt_gallery_any_more() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    key(&mut app, KeyCode::Char('g'));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(!render(&mut app).contains("gallery"));
}

#[test]
fn the_terminal_switches_of_a_profile_toggle_with_keys_and_clicks_and_are_saved() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    let screen = squash(&render(&mut app));
    assert!(screen.contains("[x] Window title") && screen.contains("[x] Prompt marks"), "{screen}");
    assert!(app.cfg.profiles["default"].title && app.cfg.profiles["default"].marks);

    let t = app.hits.prof_term;
    click(&mut app, t.x + 1, t.y); // the title row
    assert!(!app.cfg.profiles["default"].title && app.cfg.profiles["default"].marks);
    assert!(squash(&render(&mut app)).contains("[ ] Window title"));
    assert_eq!(Config::load(&app.dir).unwrap(), app.cfg);

    click(&mut app, t.x + 1, t.y + 1); // the marks row
    assert!(!app.cfg.profiles["default"].marks);
    click(&mut app, t.x + 1, t.y);
    click(&mut app, t.x + 1, t.y + 1);
    assert!(app.cfg.profiles["default"].title && app.cfg.profiles["default"].marks);
    assert_eq!(Config::load(&app.dir).unwrap(), app.cfg);
}

#[test]
fn the_terminal_switches_belong_to_the_selected_profile() {
    let (_t, mut app) = app();
    app.cfg.profiles.insert("plain".into(), config::Profile::default());
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    let names = app.profile_names();
    let plain = names.iter().position(|n| n == "plain").unwrap();
    app.prof_state.select(Some(plain));
    render(&mut app);
    let t = app.hits.prof_term;
    click(&mut app, t.x + 1, t.y);
    assert!(!app.cfg.profiles["plain"].title);
    assert!(app.cfg.profiles["default"].title, "the other profile is untouched");
}

#[test]
fn profiles_toggle_snippets_with_keyboard_and_mouse() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    let c = app.hits.chk_list;
    click(&mut app, c.x + 1, c.y); // 20-aliases off
    assert!(app.cfg.profiles["default"].snippets.is_empty());
    assert_eq!(app.prof_focus, ProfFocus::Snippets);
    key(&mut app, KeyCode::Char(' ')); // toggles again (snippets focus)
    assert_eq!(app.cfg.profiles["default"].snippets, ["20-aliases"]);
    assert_eq!(Config::load(&app.dir).unwrap(), app.cfg);
}

fn prompt_of(app: &App, profile: &str) -> Option<String> {
    app.cfg.profiles[profile].prompt.clone()
}

#[test]
fn prompt_themes_are_listed_a_to_z() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "Zed.prompt", "export PS1='z> '\n").unwrap();
    config::write_snippet(&app.dir, "mine.prompt", "export PS1='m> '\n").unwrap();
    app.reload_snippets(None);
    let names = app.theme_names();
    let mut sorted = names.clone();
    sorted.sort_by_key(|n| n.to_lowercase());
    assert_eq!(names, sorted);
    assert!(names.iter().position(|n| n == "mine.prompt") < names.iter().position(|n| n == "Zed.prompt"));
}

#[test]
fn prompt_picker_lists_themes_with_preview() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    let screen = render(&mut app);
    for s in ["Prompt","(server's own)", "af-magic", "aliens", "arrow", "(•) [x] fino", "you at server"] {
        assert!(screen.contains(s), "missing {s:?}\n{screen}");
    }
}

#[test]
fn the_prompt_list_is_wide_enough_for_its_longest_name() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    let screen = render(&mut app);
    for name in ["catppuccin-frappe", "catppuccin-macchiato"] {
        assert!(squash(&screen).contains(name), "{name} is cut off: {screen}");
    }
}

#[test]
fn arrow_keys_choose_and_save_a_prompt() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right); // focus the prompt picker
    assert_eq!(app.prof_focus, ProfFocus::Prompt);
    let names = app.theme_names();
    let next = names[names.iter().position(|n| n == prompt::DEFAULT_THEME).unwrap() + 1].as_str();
    key(&mut app, KeyCode::Down); // the default theme -> the next one: only a preview
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(prompt::DEFAULT_THEME), "moving does not apply");
    let screen = render(&mut app);
    assert!(screen.contains(&format!("(•) [x] {}", prompt::DEFAULT_THEME)) && screen.contains("Enter to use it"), "{screen}");
    assert_eq!(Config::load(&app.dir).unwrap(), app.cfg);
    key(&mut app, KeyCode::Enter); // now it is saved
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(next));
    assert!(render(&mut app).contains(&format!("(•) [x] {next}")));
    assert_eq!(Config::load(&app.dir).unwrap(), app.cfg);
    for _ in 0..names.len() + 2 {
        key(&mut app, KeyCode::Down); // stops at the last theme
    }
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(next));
    key(&mut app, KeyCode::Enter);
    assert_eq!(prompt_of(&app, "default").as_deref(), names.last().map(String::as_str));
    for _ in 0..names.len() + 2 {
        key(&mut app, KeyCode::Up); // stops at "(server's own)"
    }
    assert!(render(&mut app).contains("the server keeps its own prompt"), "the preview follows the cursor");
    assert!(prompt_of(&app, "default").is_some());
    key(&mut app, KeyCode::Enter);
    assert_eq!(prompt_of(&app, "default"), None);
}

#[test]
fn clicking_a_theme_picks_it_and_wheel_moves_it() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    let l = app.hits.prompt_list;
    click(&mut app, l.x + 8, l.y + 1); // the name of the first theme: a preview only
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(prompt::DEFAULT_THEME));
    assert_eq!(app.prompt_cursor_row(), 1);
    assert_eq!(app.prof_focus, ProfFocus::Prompt);
    wheel(&mut app, l.x + 8, l.y + 1, false);
    assert_eq!(app.prompt_cursor_row(), 2);
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(prompt::DEFAULT_THEME));
    click(&mut app, l.x + 1, l.y + 1); // the radio mark applies the row
    assert_eq!(prompt_of(&app, "default").as_deref(), Some("af-magic"));
    click(&mut app, l.x + 1, l.y); // "(server's own)"
    assert_eq!(prompt_of(&app, "default"), None);
}

#[test]
fn each_profile_keeps_its_own_prompt() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    ctrl(&mut app, 'n');
    typed(&mut app, "work");
    key(&mut app, KeyCode::Enter); // selects the new profile, which has no prompt yet
    assert_eq!(prompt_of(&app, "work"), None);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Down); // af-magic
    key(&mut app, KeyCode::Down); // aliens
    key(&mut app, KeyCode::Enter);
    assert_eq!(prompt_of(&app, "work").as_deref(), Some("aliens"));
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(prompt::DEFAULT_THEME));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(prompt_of(&app, "work").as_deref(), Some("arrow"));
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(prompt::DEFAULT_THEME)); // untouched
}

#[test]
fn prompt_choice_changes_the_payload() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    let with_theme = config::build_rc(&app.dir, &app.cfg, "default");
    assert!(with_theme.contains("export PS1="));
    key(&mut app, KeyCode::Right);
    for _ in 0..40 {
        key(&mut app, KeyCode::Up);
    }
    assert!(config::build_rc(&app.dir, &app.cfg, "default").contains("export PS1="), "moving does not apply");
    key(&mut app, KeyCode::Enter);
    assert!(!config::build_rc(&app.dir, &app.cfg, "default").contains("export PS1="));
}

#[test]
fn focus_moves_between_panes_with_left_right_esc() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    assert_eq!(app.prof_focus, ProfFocus::List);
    key(&mut app, KeyCode::Right);
    assert_eq!(app.prof_focus, ProfFocus::Prompt);
    key(&mut app, KeyCode::Right);
    assert_eq!(app.prof_focus, ProfFocus::Snippets);
    key(&mut app, KeyCode::Left);
    assert_eq!(app.prof_focus, ProfFocus::Prompt);
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.prof_focus, ProfFocus::List);
}

#[test]
fn profile_create_default_delete() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    ctrl(&mut app, 'n');
    typed(&mut app, "work");
    key(&mut app, KeyCode::Enter);
    assert!(app.cfg.profiles.contains_key("work"));
    ctrl(&mut app, 'g');
    assert_eq!(app.cfg.default_profile, "work");
    assert!(render(&mut app).contains("work *"));
    ctrl(&mut app, 'd');
    key(&mut app, KeyCode::Char('y'));
    assert!(!app.cfg.profiles.contains_key("work"));
    assert_eq!(app.cfg.default_profile, "default");
}

#[test]
fn payload_size_is_a_compact_readout_not_a_bar() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    let screen = render(&mut app);
    let size = app.payload_size("default").unwrap();
    assert!(size > 0);
    assert!(screen.contains(&format!("{size}/{} B", payload::WARN_ENCODED_LEN)), "{screen}");
    assert!(screen.contains("Payload") && !screen.contains("Payload size"), "{screen}");
}

fn many_snippets(app: &mut App, n: usize) {
    app.snippets = (0..n).map(|i| format!("snip-{i:02}")).collect();
}

#[test]
fn profile_snippets_fill_several_columns() {
    let (_t, mut app) = app();
    many_snippets(&mut app, 6);
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    assert!(app.hits.chk_rows < 6, "rows {}", app.hits.chk_rows);
    let screen = render(&mut app);
    let line = screen.lines().find(|l| l.contains("snip-00")).unwrap();
    assert!(line.contains(&format!("snip-{:02}", app.hits.chk_rows)), "the second column starts after the first: {line}");
}

/// 12 snippets on the Profiles tab with the focus on the snippet grid, and the rows of one column.
fn grid_app() -> (tempfile::TempDir, App, usize) {
    let (t, mut app) = app();
    many_snippets(&mut app, 12);
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Right); // focus snippets
    assert_eq!(app.prof_focus, ProfFocus::Snippets);
    let rows = app.hits.chk_rows;
    assert!((2..12).contains(&rows), "several columns of several rows: {rows}");
    assert_eq!(rows, app.hits.chk_list.height as usize, "a column is as tall as the pane");
    (t, app, rows)
}

#[test]
fn the_snippet_grid_runs_down_each_column_and_on_to_the_next() {
    let (_t, mut app, rows) = grid_app();
    key(&mut app, KeyCode::Down);
    assert_eq!(app.chk_state.selected(), Some(1));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Up); // the very top stays
    assert_eq!(app.chk_state.selected(), Some(0));
    for _ in 0..rows {
        key(&mut app, KeyCode::Down); // past the bottom of the column: the top of the next one
    }
    assert_eq!(app.chk_state.selected(), Some(rows));
    key(&mut app, KeyCode::Up); // past the top: the bottom of the previous column
    assert_eq!(app.chk_state.selected(), Some(rows - 1));
    for _ in 0..30 {
        key(&mut app, KeyCode::Down); // the last item stays
    }
    assert_eq!(app.chk_state.selected(), Some(11));
}

#[test]
fn left_and_right_change_the_column_and_keep_the_row() {
    let (_t, mut app, rows) = grid_app();
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Right);
    assert_eq!(app.chk_state.selected(), Some(rows + 1));
    key(&mut app, KeyCode::Left);
    assert_eq!(app.chk_state.selected(), Some(1));
    key(&mut app, KeyCode::Left); // the first column: back to the prompt list
    assert_eq!(app.prof_focus, ProfFocus::Prompt);
    // the last column can be shorter: Right goes to its last item, and then stays
    key(&mut app, KeyCode::Right);
    app.chk_state.select(Some(rows - 1));
    for _ in 0..12 {
        key(&mut app, KeyCode::Right);
    }
    assert_eq!(app.chk_state.selected(), Some(11));
}

#[test]
fn only_the_checkbox_toggles_a_snippet_and_the_name_selects_it() {
    let (_t, mut app, rows) = grid_app();
    let c = app.hits.chk_list;
    let w = app.hits.chk_colw;
    let on = |app: &App, n: &str| app.cfg.profiles["default"].snippets.contains(&n.to_string());
    click(&mut app, c.x + w + 6, c.y); // the name, first row of the second column
    assert_eq!(app.chk_state.selected(), Some(rows));
    assert!(!on(&app, &format!("snip-{rows:02}")), "the name does not toggle");
    click(&mut app, c.x + w + 1, c.y); // its checkbox
    assert!(on(&app, &format!("snip-{rows:02}")));
    click(&mut app, c.x + w + 6, c.y + 1);
    assert_eq!(app.chk_state.selected(), Some(rows + 1));
    assert!(!on(&app, &format!("snip-{:02}", rows + 1)));
}

#[test]
fn double_clicking_a_snippet_name_opens_it_in_the_snippets_tab() {
    let (_t, mut app, rows) = grid_app();
    let c = app.hits.chk_list;
    let w = app.hits.chk_colw;
    let name = format!("snip-{rows:02}");
    click(&mut app, c.x + w + 1, c.y); // a checkbox twice only toggles
    click(&mut app, c.x + w + 1, c.y);
    assert_eq!(app.tab, Tab::Profiles);
    assert!(!app.cfg.profiles["default"].snippets.contains(&name));
    click(&mut app, c.x + w + 6, c.y);
    assert_eq!(app.tab, Tab::Profiles, "one click on the name only selects");
    click(&mut app, c.x + w + 6, c.y);
    assert_eq!(app.tab, Tab::Snippets);
    assert_eq!(app.selected_snippet().as_deref(), Some(name.as_str()));
    assert_eq!(app.editor_name.as_deref(), Some(name.as_str()));
}

#[test]
fn the_wheel_moves_one_snippet_and_crosses_to_the_next_column() {
    let (_t, mut app, rows) = grid_app();
    let c = app.hits.chk_list;
    app.chk_state.select(Some(rows - 1));
    wheel(&mut app, c.x + 3, c.y, false);
    assert_eq!(app.chk_state.selected(), Some(rows), "down from the bottom: the top of the next column");
    wheel(&mut app, c.x + 3, c.y, true);
    assert_eq!(app.chk_state.selected(), Some(rows - 1), "and back");
}

#[test]
fn f2_toggles_mouse_capture_and_the_footer_says_how() {
    let (_t, mut app) = app();
    assert!(app.mouse);
    assert!(render(&mut app).contains("F2 select text"));
    key(&mut app, KeyCode::F(2));
    assert!(!app.mouse);
    let screen = render(&mut app);
    assert!(screen.contains("mouse off") && screen.contains("F2 mouse"), "{screen}");
    key(&mut app, KeyCode::F(2));
    assert!(app.mouse);
}

#[test]
fn f2_works_in_every_tab_and_while_typing() {
    let (_t, mut app) = app();
    for tab in [Tab::Hosts, Tab::Snippets, Tab::Profiles] {
        app.switch_tab(tab);
        key(&mut app, KeyCode::F(2));
        key(&mut app, KeyCode::F(2));
        assert!(app.mouse, "{tab:?}");
    }
    app.switch_tab(Tab::Snippets);
    ctrl(&mut app, 'n');
    key(&mut app, KeyCode::F(2));
    assert!(!app.mouse);
    assert!(matches!(app.mode, Mode::Input(..)), "typing is not interrupted");
}

#[test]
fn history_pane_lists_the_selected_hosts_recent_sessions() {
    let (_t, mut app) = app();
    let now = config::now_secs();
    for (host, when, secs, outcome) in
        [("alpha", now - 7200, 185, "ok"), ("beta", now - 60, 9, "failed"), ("alpha", now - 30, 12, "exit 2")]
    {
        let e = history::Entry { when, host: host.into(), secs, outcome: outcome.into() };
        history::append(&app.dir, &e).unwrap();
    }
    let screen = render(&mut app); // alpha is first in the list
    assert!(screen.contains("History: alpha (2 sessions)"), "{screen}");
    assert!(screen.contains("3m 05s") && screen.contains("exit 2"), "{screen}");
    assert!(!screen.contains("failed"), "beta's session is not shown for alpha: {screen}");
    // newest first
    assert!(screen.find("exit 2").unwrap() < screen.find("3m 05s").unwrap(), "{screen}");
    key(&mut app, KeyCode::Down);
    let screen = render(&mut app);
    assert!(screen.contains("History: beta (1 session)") && screen.contains("failed"), "{screen}");
    key(&mut app, KeyCode::Down);
    assert!(render(&mut app).contains("no sessions yet"));
}

#[test]
fn history_pane_hides_on_a_short_terminal() {
    let (_t, mut app) = app();
    let mut term = Terminal::new(TestBackend::new(110, 16)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(!text.contains("History"), "no room for it");
}

#[test]
fn ctrl_e_picks_extra_snippets_for_one_host() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "05-proxy", "export p=1").unwrap();
    app.reload_snippets(None);
    ctrl(&mut app, 'e');
    assert!(matches!(app.mode, Mode::HostSnippets(ref h) if h == "alpha"));
    let screen = render(&mut app);
    assert!(screen.contains("Snippets for this host") && !screen.contains("alpha +"), "{screen}");
    assert!(screen.contains("[x] 20-aliases") && screen.contains("[ ] 05-proxy"), "{screen}");
    key(&mut app, KeyCode::Char(' ')); // first row: 05-proxy
    assert_eq!(app.cfg.host_snippets("alpha"), ["05-proxy"]);
    assert_eq!(Config::load(&app.dir).unwrap().host_snippets("alpha"), ["05-proxy"]);
    // typing does not leak into the search box, Esc closes
    key(&mut app, KeyCode::Char('x'));
    assert!(app.filter_text().is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Normal));
    assert!(render(&mut app).contains("default+1"), "profile column shows the extra");
    // other hosts are untouched
    assert!(app.cfg.host_snippets("beta").is_empty());
}

#[test]
fn host_extras_popup_works_with_the_mouse() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "05-proxy", "x").unwrap();
    app.reload_snippets(None);
    ctrl(&mut app, 'e');
    render(&mut app);
    let list = app.hits.popup_list;
    click(&mut app, list.x + 2, list.y);
    assert_eq!(app.cfg.host_snippets("alpha"), ["05-proxy"]);
    click(&mut app, 0, 0); // outside: closes
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn ctrl_e_does_nothing_without_a_host() {
    let (_t, mut app) = app_with(vec![]);
    ctrl(&mut app, 'e');
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn prompt_snippets_are_themes_not_snippets_to_send() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "mine.prompt", "export PS1='mine\\h> '\n").unwrap();
    app.reload_snippets(None);
    assert!(app.theme_names().contains(&"mine.prompt".to_string()));
    assert!(!app.grid_items().contains(&"mine.prompt".to_string()));
    app.switch_tab(Tab::Profiles);
    // pick it with the keyboard: the list scrolls down to it
    key(&mut app, KeyCode::Right);
    let row = app.theme_names().iter().position(|n| n == "mine.prompt").unwrap() + 1;
    for _ in app.prompt_cursor_row()..row {
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Enter);
    assert_eq!(prompt_of(&app, "default").as_deref(), Some("mine.prompt"));
    let screen = render(&mut app);
    assert!(screen.contains("(•) [x] mine.prompt"), "listed and selected in the prompt picker: {screen}");
    assert!(screen.contains("mine"), "preview shows the user's theme: {screen}");
}

#[test]
fn e_copies_a_builtin_theme_and_opens_it_in_the_editor() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right); // prompt list, "fino" is selected
    ctrl(&mut app, 'e');
    assert_eq!(app.tab, Tab::Snippets);
    assert!(app.editor_focus);
    assert_eq!(app.editor_name.as_deref(), Some("fino.prompt"));
    // the copy holds the PS1 string alone
    let ps1 = prompt::extract_ps1(prompt::theme("fino").unwrap()).unwrap();
    assert_eq!(config::read_snippet(&app.dir, "fino.prompt").unwrap(), format!("{ps1}\n"));
    assert_eq!(prompt_of(&app, "default").as_deref(), Some("fino.prompt"));
    // editing and leaving saves, and the profile sends the edited prompt
    typed(&mut app, "mine ");
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('y'));
    assert!(config::build_rc(&app.dir, &app.cfg, "default").contains("export PS1='mine "));
    // a second copy of the same theme does not overwrite the first
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right);
    app.set_prompt_index(app.theme_names().iter().position(|n| n == "fino").unwrap() + 1);
    ctrl(&mut app, 'e');
    assert_eq!(app.editor_name.as_deref(), Some("fino-2.prompt"));
    assert!(config::read_snippet(&app.dir, "fino.prompt").unwrap().starts_with("mine "));
}

#[test]
fn e_with_the_servers_own_prompt_starts_a_new_theme_from_the_default() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right);
    app.set_prompt_index(0);
    ctrl(&mut app, 'e');
    assert_eq!(app.editor_name.as_deref(), Some("my-prompt.prompt"));
    let ps1 = prompt::extract_ps1(prompt::theme(prompt::DEFAULT_THEME).unwrap()).unwrap();
    assert_eq!(config::read_snippet(&app.dir, "my-prompt.prompt").unwrap(), format!("{ps1}\n"));
}

#[test]
fn deleting_a_user_theme_resets_profiles_that_used_it() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "mine.prompt", "export PS1='x'\n").unwrap();
    app.reload_snippets(None);
    app.cfg.set_prompt("default", Some("mine.prompt"));
    app.delete_snippet("mine.prompt");
    assert_eq!(prompt_of(&app, "default"), None);
}

#[test]
fn non_shell_snippets_are_not_colored_as_bash() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "t.tmux", "\" a vim comment\nset number\n").unwrap();
    app.reload_snippets(Some("t.tmux"));
    app.switch_tab(Tab::Snippets);
    let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let ed = app.hits.editor;
    let buf = term.backend().buffer();
    // `set` is not a bash builtin here, and the quote must not turn the line green
    assert_eq!(buf[(ed.x, ed.y)].fg, Color::Reset);
    assert_eq!(buf[(ed.x + 3, ed.y)].fg, Color::Reset);
}

#[test]
fn editor_colors_bash_syntax_and_survives_horizontal_scroll() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Snippets);
    app.editor.lines = vec!["# note".into(), "alias ll='ls -l' # x".into()];
    let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let ed = app.hits.editor;
    let buf = term.backend().buffer();
    let fg = |x: u16, y: u16| buf[(ed.x + x, ed.y + y)].fg;
    assert_eq!(fg(0, 0), Color::DarkGray, "comment");
    assert_eq!(fg(0, 1), Color::Blue, "builtin alias");
    assert_eq!(fg(6, 1), Color::Cyan, "assignment name ll");
    assert_eq!(fg(9, 1), Color::Green, "string");
    // scrolled right: the same characters keep their color
    (app.editor.row, app.editor.col, app.editor.left) = (1, 12, 9);
    term.draw(|f| app.draw(f)).unwrap();
    let buf = term.backend().buffer();
    assert_eq!(buf[(ed.x, ed.y + 1)].fg, Color::Green);
    assert_eq!(buf[(ed.x, ed.y + 1)].symbol(), "'");
}

#[test]
fn selection_highlight_does_not_cover_the_scrollbar() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right); // focus the prompt list so the selection is highlighted
    let mut term = Terminal::new(TestBackend::new(100, 18)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let list = app.hits.prompt_list;
    let x = list.x + list.width - 1;
    let buf = term.backend().buffer();
    let mut bar_cells = 0;
    for y in list.y..list.y + list.height {
        let cell = &buf[(x, y)];
        if cell.symbol() != " " {
            bar_cells += 1;
        }
        assert!(!cell.modifier.contains(Modifier::REVERSED), "row {y} highlights the scrollbar column");
    }
    assert!(bar_cells > 0, "expected a scrollbar in the last column");
}

#[test]
fn long_lists_get_a_scrollbar_and_short_ones_do_not() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    // the theme picker is taller than a short terminal
    let mut term = Terminal::new(TestBackend::new(100, 18)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains('█') || text.contains('▐') || text.contains('║'), "no scrollbar thumb: {text}");
    let mut term = Terminal::new(TestBackend::new(100, 60)).unwrap();
    app.switch_tab(Tab::Hosts);
    term.draw(|f| app.draw(f)).unwrap();
    let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(!text.contains('█'), "scrollbar on a list that fits");
}

#[test]
fn tiny_terminal_does_not_panic() {
    let (_t, mut app) = app();
    for tab in [Tab::Hosts, Tab::Snippets, Tab::Profiles] {
        app.switch_tab(tab);
        let mut term = Terminal::new(TestBackend::new(20, 6)).unwrap();
        term.draw(|f| app.draw(f)).unwrap();
    }
}

#[test]
fn default_sort_is_favorites_then_name() {
    let (_t, mut app) = sortable();
    assert_eq!(order(&app), ["amy", "Bob", "zed"]);
    app.cfg.mark_used("zed");
    assert_eq!(order(&app), ["amy", "Bob", "zed"], "a recent connection does not move a host");
    app.cfg.toggle_favorite("zed");
    assert_eq!(order(&app), ["zed", "amy", "Bob"]);
}

#[test]
fn header_click_sorts_then_reverses() {
    let (_t, mut app) = sortable();
    render(&mut app);
    click_header(&mut app, SortKey::Target);
    assert_eq!(order(&app), ["zed", "Bob", "amy"]);
    click_header(&mut app, SortKey::Target);
    assert_eq!(order(&app), ["amy", "Bob", "zed"]);
    click_header(&mut app, SortKey::Host);
    assert_eq!(order(&app), ["amy", "Bob", "zed"]); // case-insensitive, ascending again
    click_header(&mut app, SortKey::Host);
    assert_eq!(order(&app), ["zed", "Bob", "amy"]);
    click_header(&mut app, SortKey::Smart);
    assert_eq!(app.cfg.sort, SortKey::Smart);
    assert!(!app.cfg.sort_reverse);
}

#[test]
fn ctrl_s_cycles_and_ctrl_r_reverses() {
    let (_t, mut app) = sortable();
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.sort, SortKey::Host);
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.sort, SortKey::Target);
    assert_eq!(order(&app), ["zed", "Bob", "amy"]);
    ctrl(&mut app, 'r');
    assert_eq!(order(&app), ["amy", "Bob", "zed"]);
    ctrl(&mut app, 's'); // moving to the next key resets the direction
    assert_eq!((app.cfg.sort, app.cfg.sort_reverse), (SortKey::Profile, false));
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.sort, SortKey::Env);
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.sort, SortKey::Source);
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.sort, SortKey::LastUsed);
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.sort, SortKey::Smart); // full cycle
}

#[test]
fn last_used_sorts_newest_first_and_never_used_stay_last() {
    let (_t, mut app) = sortable();
    app.cfg.hosts.entry("zed".into()).or_default().last_used = Some(100);
    app.cfg.hosts.entry("Bob".into()).or_default().last_used = Some(200);
    app.cfg.sort = SortKey::LastUsed;
    assert_eq!(order(&app), ["Bob", "zed", "amy"]);
    app.cfg.sort_reverse = true;
    assert_eq!(order(&app), ["zed", "Bob", "amy"]); // oldest first, never-used still last
}

#[test]
fn profile_sort_groups_by_profile_name() {
    let (_t, mut app) = sortable();
    app.cfg.add_profile("work").unwrap();
    app.cfg.hosts.entry("amy".into()).or_default().profile = Some("work".into());
    app.cfg.hosts.entry("Bob".into()).or_default().profile = Some(config::PROFILE_OFF.into());
    app.cfg.sort = SortKey::Profile;
    // "default" < "off" < "work"
    assert_eq!(order(&app), ["zed", "Bob", "amy"]);
}

#[test]
fn sort_keeps_the_selected_host_selected() {
    let (_t, mut app) = sortable();
    render(&mut app);
    key(&mut app, KeyCode::Down); // Bob
    assert_eq!(app.hosts[app.selected_host().unwrap()].alias, "Bob");
    click_header(&mut app, SortKey::Target);
    assert_eq!(app.hosts[app.selected_host().unwrap()].alias, "Bob");
    ctrl(&mut app, 'r');
    assert_eq!(app.hosts[app.selected_host().unwrap()].alias, "Bob");
}

#[test]
fn sort_choice_is_saved_and_restored() {
    let (_t, mut app) = sortable();
    render(&mut app);
    click_header(&mut app, SortKey::Target);
    click_header(&mut app, SortKey::Target);
    let loaded = Config::load(&app.dir).unwrap();
    assert_eq!((loaded.sort, loaded.sort_reverse), (SortKey::Target, true));
    let text = std::fs::read_to_string(app.dir.join("config.toml")).unwrap();
    assert!(text.contains("sort = \"target\""), "{text}");
}

#[test]
fn default_sort_is_not_written_to_config() {
    let (_t, app) = sortable();
    app.cfg.save(&app.dir).unwrap();
    let text = std::fs::read_to_string(app.dir.join("config.toml")).unwrap();
    assert!(!text.contains("sort"), "{text}");
}

#[test]
fn header_shows_arrow_on_active_column() {
    let (_t, mut app) = sortable();
    let screen = render(&mut app);
    assert!(!screen.contains('▲') && !screen.contains('▼'), "{screen}");
    click_header(&mut app, SortKey::Host);
    let screen = render(&mut app);
    assert!(screen.contains("host ▲"), "{screen}");
    click_header(&mut app, SortKey::Host);
    assert!(render(&mut app).contains("host ▼"));
    click_header(&mut app, SortKey::LastUsed);
    assert!(render(&mut app).contains("last used ▼")); // newest first is descending
}

#[test]
fn header_click_does_not_connect_or_select() {
    let (_t, mut app) = sortable();
    render(&mut app);
    click_header(&mut app, SortKey::Host);
    click_header(&mut app, SortKey::Host);
    assert!(app.pending_connect.is_none());
}

#[test]
fn sort_key_columns_map_correctly() {
    let c = Cols::default();
    assert_eq!(sort_key_at(0, c), SortKey::Smart);
    assert_eq!(sort_key_at(COL_STAR, c), SortKey::Host);
    assert_eq!(sort_key_at(COL_STAR + COL_ALIAS, c), SortKey::Target);
    assert_eq!(sort_key_at(COL_STAR + COL_ALIAS + COL_TARGET, c), SortKey::Profile);
    assert_eq!(sort_key_at(COL_STAR + COL_ALIAS + COL_TARGET + COL_PROFILE, c), SortKey::Env);
    assert_eq!(sort_key_at(COL_STAR + COL_ALIAS + COL_TARGET + COL_PROFILE + COL_ENV, c), SortKey::Source);
    assert_eq!(sort_key_at(COL_STAR + COL_ALIAS + COL_TARGET + COL_PROFILE + COL_ENV + COL_SOURCE, c), SortKey::LastUsed);
    // A wider host column pushes the others right.
    let wide = Cols { alias: 40, ..c };
    assert_eq!(sort_key_at(COL_STAR + COL_ALIAS, wide), SortKey::Host);
    assert_eq!(sort_key_at(COL_STAR + 40, wide), SortKey::Target);
}

/// Dev aid: `cargo test dump_screens -- --ignored --nocapture` prints every tab.
#[test]
#[ignore]
fn dump_screens() {
    let (_t, mut app) = app();
    app.cfg.toggle_favorite("beta");
    app.cfg.mark_used("gamma");
    for tab in [Tab::Hosts, Tab::Snippets, Tab::Profiles] {
        app.switch_tab(tab);
        println!("{}\n{}", "=".repeat(110), render(&mut app));
    }
    app.switch_tab(Tab::Snippets);
    key(&mut app, KeyCode::Char('g'));
    println!("{}\n{}", "=".repeat(110), render(&mut app));
}

#[test]
fn helpers() {
    assert!(fuzzy("abc", "a-big-cat"));
    assert!(!fuzzy("acb", "abc"));
    assert_eq!(truncate("abcdef", 4), "abc…");
    assert_eq!(truncate("ab", 4), "ab  ");
}

#[test]
fn editor_title_shows_the_real_file_name_for_every_kind() {
    let (_t, mut app) = app();
    for (name, shown) in [("20-aliases", "20-aliases.sh"), ("v.vim", "v.vim"), ("t.tmux", "t.tmux"), ("i.inputrc", "i.inputrc"), ("p.prompt", "p.prompt")] {
        config::write_snippet(&app.dir, name, "x\n").unwrap();
        app.reload_snippets(Some(name));
        app.switch_tab(Tab::Snippets);
        let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
        term.draw(|f| app.draw(f)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains(&format!(" {shown} ")), "{name}: {screen}");
        assert!(!screen.contains(&format!("{shown}.sh")), "{name}");
    }
}

#[test]
fn prompt_themes_are_colored_as_bash() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "mine.prompt", "# note
export PS1='x'
").unwrap();
    app.reload_snippets(Some("mine.prompt"));
    app.switch_tab(Tab::Snippets);
    let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let ed = app.hits.editor;
    let buf = term.backend().buffer();
    assert_eq!(buf[(ed.x, ed.y)].fg, Color::DarkGray, "comment");
}

#[test]
fn a_plain_ps1_prompt_file_gets_a_preview_but_no_bash_colors() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "p.prompt", "# not a comment\n").unwrap();
    app.reload_snippets(Some("p.prompt"));
    app.switch_tab(Tab::Snippets);
    let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let ed = app.hits.editor;
    let buf = term.backend().buffer();
    assert_eq!(buf[(ed.x, ed.y)].fg, Color::Reset, "a # is part of the string, not a comment");
    app.editor.lines = vec![r"\u@\h".into()];
    term.draw(|f| app.draw(f)).unwrap();
    let buf = term.backend().buffer();
    assert_ne!(buf[(ed.x, ed.y)].fg, Color::Reset, "prompt escapes are colored");
    assert_eq!(buf[(ed.x + 2, ed.y)].fg, Color::Reset, "the @ is plain");
    let text: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains("Prompt preview"));
}

#[test]
fn vim_snippets_are_colored_as_vim_script() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "v.vim", "\" note
set number
").unwrap();
    app.reload_snippets(Some("v.vim"));
    app.switch_tab(Tab::Snippets);
    let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let ed = app.hits.editor;
    let buf = term.backend().buffer();
    assert_eq!(buf[(ed.x, ed.y)].fg, Color::DarkGray, "comment");
    assert_eq!(buf[(ed.x, ed.y + 1)].fg, Color::Magenta, "set");
    assert_eq!(buf[(ed.x + 4, ed.y + 1)].fg, Color::Cyan, "option name");
}

#[test]
fn snippet_names_are_colored_by_kind() {
    let (_t, mut app) = app();
    for n in ["t.tmux", "i.inputrc", "p.prompt"] {
        config::write_snippet(&app.dir, n, "x").unwrap();
    }
    app.reload_snippets(None);
    app.switch_tab(Tab::Snippets);
    let mut term = Terminal::new(TestBackend::new(100, 40)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let list = app.hits.snip_list;
    let buf = term.backend().buffer();
    for (i, name) in app.snippets.iter().enumerate() {
        let want = match name.as_str() {
            "t.tmux" => Color::Yellow,
            n if n.ends_with(".inputrc") => Color::LightBlue,
            "p.prompt" => Color::Magenta,
            n if n.ends_with(".vim") => Color::Cyan, // the vim presets
            _ => Color::Green, // shell snippets
        };
        assert_eq!(buf[(list.x, list.y + i as u16)].fg, want, "{name}");
    }
}

#[test]
fn the_host_list_shows_where_each_host_came_from_and_can_sort_by_it() {
    let mut known = host("kh", "10.0.0.7");
    known.source = Source::KnownHosts;
    let (_t, mut app) = app_with(vec![known, host("zed", "10.0.0.1"), host("amy", "10.0.0.2")]);
    let screen = render(&mut app);
    assert!(screen.contains("source"), "{screen}");
    let row = |name: &str| screen.lines().find(|l| l.contains(name)).unwrap().to_string();
    assert!(row("kh").contains("known_hosts"), "{screen}");
    assert!(row("zed").contains("config") && !row("zed").contains("known_hosts"), "{screen}");
    click_header(&mut app, SortKey::Source);
    assert_eq!(app.cfg.sort, SortKey::Source);
    assert_eq!(order(&app), ["amy", "zed", "kh"], "config hosts first, then by name");
    click_header(&mut app, SortKey::Source);
    assert_eq!(order(&app), ["kh", "zed", "amy"], "reversed");
}

#[test]
fn ctrl_o_edits_the_connection_options_of_a_host() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    let screen = render(&mut app);
    assert!(screen.contains("alpha: connection options"));
    let screen = squash(&screen);
    for hint in ["Tab next field", "^N new", "^R rename", "^D delete", "Enter connect once", "^S save all", "Esc cancel"] {
        assert!(screen.contains(hint), "{hint} missing: {screen}");
    }
    typed(&mut app, "root");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "22x22"); // the port takes digits only
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "~/.ssh/work");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "bastion");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "3x0"); // the keep-alive takes digits only
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "-o ForwardAgent=yes");
    ctrl(&mut app, 's'); // save

    let p = &app.cfg.hosts["alpha"];
    assert_eq!((p.user.as_str(), p.port.as_str(), p.identity.as_str()), ("root", "2222", "~/.ssh/work"));
    assert_eq!((p.jump.as_str(), p.keepalive.as_str(), p.args.as_str()), ("bastion", "30", "-o ForwardAgent=yes"));
    assert_eq!(Config::load(&app.dir).unwrap().hosts["alpha"], *p, "saved");
    let screen = render(&mut app);
    assert!(!screen.contains("connection options"), "form closed: {screen}");
    assert!(screen.contains("root@10.0.0.1:2222"), "the target shows the user and port: {screen}");

    key(&mut app, KeyCode::Enter);
    assert_eq!(
        app.pending_connect,
        Some(
            ["-l", "root", "-p", "2222", "-i", "~/.ssh/work", "-J", "bastion", "-o", "ServerAliveInterval=30", "-o", "ForwardAgent=yes", "alpha"]
                .map(String::from)
                .to_vec()
        )
    );
}

#[test]
fn the_options_form_shows_the_ssh_config_values_and_esc_discards() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    let screen = render(&mut app);
    assert!(screen.contains("me"), "the user from ~/.ssh/config is the hint: {screen}");
    typed(&mut app, "root");
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('y')); // discard
    assert!(app.cfg.hosts.get("alpha").is_none_or(|p| p.user.is_empty()));
    assert!(!render(&mut app).contains("connection options"));
}

#[test]
fn esc_asks_before_throwing_away_unsaved_changes() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    key(&mut app, KeyCode::Esc);
    assert!(!render(&mut app).contains("connection options"), "nothing to lose: closes at once");

    ctrl(&mut app, 'o');
    new_options(&mut app, "root");
    let screen = render(&mut app);
    assert!(screen.contains("(unsaved)"), "{screen}");
    key(&mut app, KeyCode::Esc);
    let screen = render(&mut app);
    assert!(screen.contains("discard the changes") && screen.contains("keep editing"), "{screen}");
    key(&mut app, KeyCode::Char('n')); // keep editing
    assert!(render(&mut app).contains("connection options"));
    assert!(!render(&mut app).contains("discard the changes"));

    key(&mut app, KeyCode::Esc);
    ctrl(&mut app, 's'); // save from the prompt
    assert!(app.cfg.hosts["alpha"].options.contains_key("root"));
    assert!(!render(&mut app).contains("connection options"));

    // Typing and then undoing the typing leaves nothing to lose.
    ctrl(&mut app, 'o');
    typed(&mut app, "x");
    key(&mut app, KeyCode::Backspace);
    key(&mut app, KeyCode::Esc);
    assert!(!render(&mut app).contains("connection options"));
}

#[test]
fn a_click_outside_asks_too_and_y_discards() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    typed(&mut app, "root");
    render(&mut app);
    click(&mut app, 0, 0);
    assert!(render(&mut app).contains("discard the changes"), "asked instead of closing");
    key(&mut app, KeyCode::Char('y'));
    assert!(!render(&mut app).contains("connection options"));
    assert!(app.cfg.hosts.get("alpha").is_none_or(|p| p.user.is_empty()));
}

#[test]
fn a_bad_port_is_refused_and_an_emptied_form_clears_the_saved_options() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    typed(&mut app, "root");
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.hosts["alpha"].user, "root");

    ctrl(&mut app, 'o');
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "99999");
    ctrl(&mut app, 's');
    let screen = render(&mut app);
    assert!(screen.contains("port must be"), "{screen}");
    assert!(screen.contains("connection options"), "the form stays open: {screen}");
    assert!(app.cfg.hosts["alpha"].port.is_empty());
    ctrl(&mut app, 'u'); // clear the port
    key(&mut app, KeyCode::BackTab); // back to the user
    ctrl(&mut app, 'u');
    ctrl(&mut app, 's');
    assert!(!app.cfg.hosts["alpha"].has_overrides());
    assert!(render(&mut app).contains("uses ~/.ssh/config again"));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(vec!["alpha".to_string()]), "plain again");
}

#[test]
fn enter_in_the_form_connects_once_without_saving() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    typed(&mut app, "root");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "2200");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "root", "-p", "2200", "alpha"].map(String::from).to_vec()));
    assert!(!render(&mut app).contains("connection options"), "the form closed");
    assert!(app.cfg.hosts.get("alpha").is_none_or(|p| !p.has_overrides()), "nothing saved");
    assert!(Config::load(&app.dir).unwrap().hosts.get("alpha").is_none_or(|p| !p.has_overrides()));

    // The next plain connect has no trace of it.
    app.pending_connect = None;
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(vec!["alpha".to_string()]));
}

#[test]
fn a_one_off_connect_builds_on_the_saved_options_only_through_the_form() {
    let (_t, mut app) = app();
    app.cfg.hosts.entry("alpha".into()).or_default().user = "admin".into();
    ctrl(&mut app, 'o');
    assert!(render(&mut app).contains("admin"), "the form starts from the saved options");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "2200");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "admin", "-p", "2200", "alpha"].map(String::from).to_vec()));
    assert!(app.cfg.hosts["alpha"].port.is_empty(), "the port was for this time only");
    assert_eq!(app.cfg.hosts["alpha"].user, "admin", "the saved user is unchanged");
}

#[test]
fn a_typed_user_at_host_picks_the_host_named_exactly_and_the_user() {
    let (_t, mut app) = app();
    typed(&mut app, "root@beta");
    let screen = render(&mut app);
    assert!(screen.contains("connect as root"), "{screen}");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "root", "beta"].map(String::from).to_vec()));

    // The typed user wins over the host's saved one: ssh keeps the first -l.
    app.cfg.hosts.entry("beta".into()).or_default().user = "admin".into();
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "root", "-l", "admin", "beta"].map(String::from).to_vec()));
}

#[test]
fn a_typed_user_at_part_of_a_name_connects_to_the_text_until_an_arrow_key() {
    let (_t, mut app) = app_with(vec![host("portainer1", "10.0.0.1"), host("portainer2", "10.0.0.2")]);
    typed(&mut app, "root@portainer");
    assert_eq!(app.visible().len(), 2, "both are listed");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["root@portainer"].map(String::from).to_vec()));
    app.pending_connect = None;
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "root", "portainer1"].map(String::from).to_vec()));
}

#[test]
fn a_typed_user_at_new_host_connects_to_it_not_to_a_loose_match() {
    let (_t, mut app) = app_with(vec![host("prod-es-common-old.example.com.au", "10.0.0.1")]);
    typed(&mut app, "me@prod-es-common.example.com");
    assert_eq!(app.visible().len(), 1, "the loose match is still listed");
    assert_eq!(app.selected_host(), None, "but it is not picked");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["me@prod-es-common.example.com"].map(String::from).to_vec()));
    app.pending_connect = None;
    key(&mut app, KeyCode::Down);
    assert_eq!(app.selected_host(), Some(0), "an arrow key picks the first row");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "me", "prod-es-common-old.example.com.au"].map(String::from).to_vec()));
}

#[test]
fn esc_clears_the_host_of_a_user_at_host_search_first() {
    let (_t, mut app) = app();
    typed(&mut app, "root@bet");
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.filter_text(), "root@");
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.filter_text(), "");
    typed(&mut app, "bet");
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.filter_text(), "", "no user: one Esc clears all");
}

#[test]
fn text_with_spaces_or_no_user_is_not_a_user_at_host_search() {
    let (_t, mut app) = app();
    typed(&mut app, "-p 22 me@new.host");
    assert_eq!(app.filter_parts().0, None);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-p", "22", "me@new.host"].map(String::from).to_vec()));
    let (_t2, mut app2) = app_with(vec![host("alpha", "10.0.0.1")]);
    typed(&mut app2, "@alpha");
    assert_eq!(app2.filter_parts().0, None, "an empty user is no user");
}

fn new_options(app: &mut App, name: &str) {
    ctrl(app, 'n');
    typed(app, name);
    key(app, KeyCode::Enter);
}

#[test]
fn named_sets_are_added_edited_saved_and_connect_with_the_picker() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    typed(&mut app, "me");
    new_options(&mut app, "root");
    assert!(render(&mut app).contains("root"), "the new options are shown and selected");
    ctrl(&mut app, 'u'); // the copy of the default options: change the user
    typed(&mut app, "root");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "2200");
    new_options(&mut app, "deploy");
    ctrl(&mut app, 'u');
    typed(&mut app, "deploy");
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "bastion");
    ctrl(&mut app, 's');

    let p = &app.cfg.hosts["alpha"];
    assert_eq!(p.user, "me");
    assert_eq!(p.options["root"].user, "root");
    assert_eq!(p.options["root"].port, "2200");
    assert_eq!((p.options["deploy"].user.as_str(), p.options["deploy"].jump.as_str()), ("deploy", "bastion"));
    assert_eq!(Config::load(&app.dir).unwrap().hosts["alpha"], *p, "saved");

    // A plain Enter still uses the default options.
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "me", "alpha"].map(String::from).to_vec()));

    // Ctrl-L picks one of the options.
    app.pending_connect = None;
    ctrl(&mut app, 'l');
    let screen = render(&mut app);
    assert!(screen.contains("connect to alpha with") && screen.contains("deploy") && screen.contains("-l root -p 2200"), "{screen}");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "root", "-p", "2200", "alpha"].map(String::from).to_vec()));
    assert!(!render(&mut app).contains("connect to alpha with"), "the picker closed");
}

#[test]
fn the_hints_of_the_options_form_keep_their_row_when_the_profile_row_comes_and_goes() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    let row_of = |screen: &str| screen.lines().position(|l| l.contains("Enter connect once")).unwrap();
    let on_default = row_of(&render(&mut app));
    new_options(&mut app, "root");
    assert_eq!(row_of(&render(&mut app)), on_default);
    key(&mut app, KeyCode::Left);
    assert_eq!(row_of(&render(&mut app)), on_default);
}

#[test]
fn the_fields_are_hidden_while_a_name_is_typed() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    ctrl(&mut app, 'n');
    let screen = render(&mut app);
    assert!(screen.contains("New options") && screen.contains("Enter add"), "{screen}");
    assert!(!screen.contains("Identity file") && !screen.contains("bastion.example.com"), "{screen}");
    key(&mut app, KeyCode::Esc);
    assert!(render(&mut app).contains("Identity file"));
}

#[test]
fn named_options_can_pick_a_profile_and_the_picker_shows_it() {
    let (_t, mut app) = app();
    app.cfg.profiles.insert("minimal".into(), Default::default());
    ctrl(&mut app, 'o');
    for _ in 0..6 {
        key(&mut app, KeyCode::Tab);
    }
    typed(&mut app, "x");
    assert_eq!(form_text(&app, 0), "x", "the default options have no profile row: Tab comes back to the user");
    assert!(!render(&mut app).contains("Profile  "), "the default options have no profile row");
    ctrl(&mut app, 'u');
    new_options(&mut app, "root");
    for _ in 0..4 {
        key(&mut app, KeyCode::Tab);
    }
    typed(&mut app, "nope");
    ctrl(&mut app, 's');
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("no profile named nope")), "{:?}", app.shown_status());
    assert!(app.cfg.hosts.get("alpha").is_none_or(|p| p.options.is_empty()), "nothing was saved");
    ctrl(&mut app, 'u');
    ctrl(&mut app, 'k');
    let screen = render(&mut app);
    assert!(screen.contains("minimal") && screen.contains("off"), "the list holds the profiles and off: {screen}");
    typed(&mut app, "x"); // a letter of no profile closes the list
    ctrl(&mut app, 'u');
    typed(&mut app, "mini");
    ctrl(&mut app, 'k');
    key(&mut app, KeyCode::Enter); // takes the match from the open list
    assert_eq!(form_text(&app, PROFILE_ROW), "minimal");
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.hosts["alpha"].options["root"].profile, "minimal");
    assert_eq!(Config::load(&app.dir).unwrap().hosts["alpha"].options["root"].profile, "minimal", "saved");
    assert_eq!(app.cfg.hosts["alpha"].default_options().profile, "");
    ctrl(&mut app, 'l');
    assert!(render(&mut app).contains("profile minimal"), "the picker shows the profile");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.connect_profile.as_deref(), Some("minimal"));
    app.pending_connect = None;
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.connect_profile, None, "a plain connect clears it");
}

#[test]
fn left_and_right_switch_sets_and_keep_the_edits() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    typed(&mut app, "me");
    new_options(&mut app, "root");
    ctrl(&mut app, 'u');
    typed(&mut app, "root");
    key(&mut app, KeyCode::Left); // back to default
    assert!(render(&mut app).contains("me"));
    key(&mut app, KeyCode::Right); // and to root again
    key(&mut app, KeyCode::Enter); // connect with the options on screen
    assert_eq!(app.pending_connect, Some(["-l", "root", "alpha"].map(String::from).to_vec()));
    // New named options that are used right away are kept, but the default ones were not saved.
    let p = &app.cfg.hosts["alpha"];
    assert_eq!(p.options["root"].user, "root");
    assert_eq!(p.user, "", "the unsaved default stays unsaved");
    assert_eq!(Config::load(&app.dir).unwrap().hosts["alpha"].options["root"].user, "root");
}

#[test]
fn connecting_with_edited_saved_options_does_not_change_them() {
    let (_t, mut app) = app();
    app.cfg.hosts.entry("alpha".into()).or_default().options.insert(
        "root".into(),
        config::ConnOptions { user: "root".into(), ..Default::default() },
    );
    ctrl(&mut app, 'o');
    ctrl_code(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "2200");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "root", "-p", "2200", "alpha"].map(String::from).to_vec()));
    assert_eq!(app.cfg.hosts["alpha"].options["root"].port, "", "an edit of saved options stays ad hoc");
}

#[test]
fn the_picker_moves_when_its_title_bar_is_dragged() {
    let (_t, mut app) = app();
    app.cfg.hosts.entry("alpha".into()).or_default().options.insert("root".into(), Default::default());
    ctrl(&mut app, 'l');
    render(&mut app);
    let before = app.hits.picker_area;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), before.x + 4, before.y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), before.x + 9, before.y + 3);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), before.x + 9, before.y + 3);
    render(&mut app);
    let after = app.hits.picker_area;
    assert_eq!((after.x, after.y), (before.x + 5, before.y + 3));
    assert!(matches!(app.mode, Mode::OptionsPicker(_)), "still open");
    key(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'l');
    render(&mut app);
    assert_eq!(app.hits.picker_area, before, "centred again on reopening");
}

#[test]
fn the_options_form_is_wide_enough_for_its_key_hints() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    let screen = squash(&render(&mut app));
    for hint in [
        "Enter connect once Esc cancel Tab next field",
        "←/→ switch ^N new ^R rename ^D delete",
        "^S save all ^U clear field",
    ] {
        assert!(screen.contains(hint), "{hint}: {screen}");
    }
}

#[test]
fn a_set_can_be_deleted_and_its_name_must_be_new() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    new_options(&mut app, "root");
    ctrl(&mut app, 'n');
    typed(&mut app, "root");
    key(&mut app, KeyCode::Enter);
    assert!(render(&mut app).contains("already exists"));
    key(&mut app, KeyCode::Esc); // cancels the name, not the form
    assert!(render(&mut app).contains("connection options"));
    new_options(&mut app, "default");
    assert!(render(&mut app).contains("already exists"));
    key(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'd');
    ctrl(&mut app, 's');
    assert!(app.cfg.hosts["alpha"].options.is_empty(), "root deleted");
}

#[test]
fn the_picker_needs_named_sets() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'l');
    assert!(render(&mut app).contains("no named options"));
    assert!(app.pending_connect.is_none());
}

#[test]
fn a_bad_port_in_any_set_stops_the_save() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    new_options(&mut app, "root");
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "99999");
    key(&mut app, KeyCode::Left); // the bad value stays in the root set
    ctrl(&mut app, 's');
    let screen = render(&mut app);
    assert!(screen.contains("root: port must be"), "{screen}");
    assert!(app.cfg.hosts.get("alpha").is_none_or(|p| p.options.is_empty()), "nothing saved");
}

#[test]
fn the_options_form_takes_clicks_on_fields_and_sets_but_not_on_hints() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    typed(&mut app, "me");
    render(&mut app);

    // Add a set, then name it.
    ctrl(&mut app, 'n');
    typed(&mut app, "root");
    key(&mut app, KeyCode::Enter);
    render(&mut app);
    assert_eq!(app.hits.form_options.len(), 2);

    // A click on a field focuses it.
    let f = app.hits.form_fields;
    click(&mut app, f.x + 20, f.y + 3); // Jump host
    typed(&mut app, "bastion");
    // A click on a set name switches to it.
    let (default_tab, _) = app.hits.form_options[0].clone();
    click(&mut app, default_tab.x, default_tab.y);
    assert!(render(&mut app).contains("me"));
    let (root_tab, _) = app.hits.form_options[1].clone();
    click(&mut app, root_tab.x, root_tab.y);
    assert!(render(&mut app).contains("bastion"), "the edit stayed in the root set");

    // A hint is text: a click on it does nothing.
    let screen = render(&mut app);
    let row = screen.lines().position(|l| l.contains("Enter connect once")).unwrap() as u16;
    let col = screen.lines().nth(row as usize).unwrap().find("Enter connect once").unwrap() as u16;
    click(&mut app, col, row);
    assert_eq!(app.pending_connect, None);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(["-l", "me", "-J", "bastion", "alpha"].map(String::from).to_vec()));
}

#[test]
fn a_click_outside_the_options_form_closes_it_and_the_wheel_leaves_the_focus_alone() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    render(&mut app);
    app.on_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 40,
        row: 12,
        modifiers: KeyModifiers::NONE,
    }));
    typed(&mut app, "root");
    ctrl(&mut app, 's');
    assert_eq!(app.cfg.hosts["alpha"].user, "root", "the wheel did not move off the user");
    assert_eq!(app.cfg.hosts["alpha"].port, "");

    ctrl(&mut app, 'o');
    render(&mut app);
    click(&mut app, 0, 0);
    assert!(!render(&mut app).contains("connection options"));
}

#[test]
fn the_set_picker_connects_on_a_click_and_closes_on_an_outside_click() {
    let (_t, mut app) = app();
    app.cfg.hosts.entry("alpha".into()).or_default().options.insert(
        "root".into(),
        config::ConnOptions { user: "root".into(), ..Default::default() },
    );
    ctrl(&mut app, 'l');
    render(&mut app);
    click(&mut app, 0, 0);
    assert!(!render(&mut app).contains("connect to alpha with"));
    assert!(app.pending_connect.is_none());

    ctrl(&mut app, 'l');
    render(&mut app);
    let list = app.hits.picker_list;
    click(&mut app, list.x + 2, list.y + 1); // the second row: root
    assert_eq!(app.pending_connect, Some(["-l", "root", "alpha"].map(String::from).to_vec()));
}

fn mouse(app: &mut App, kind: MouseEventKind, x: u16, y: u16) {
    app.on_event(Event::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE }));
}

#[test]
fn the_options_popup_moves_when_its_title_bar_is_dragged() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    render(&mut app);
    let before = app.hits.form_area;
    let (x, y) = (before.x + 5, before.y);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), x, y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), x + 6, y + 2);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), x + 6, y + 2);
    render(&mut app);
    let after = app.hits.form_area;
    assert_eq!((after.x, after.y), (before.x + 6, before.y + 2));
    assert!(matches!(app.mode, Mode::HostForm(_)), "the drag did not close it");

    // A click on a field still works at the new place, and a drag far away stops at the edge.
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), after.x + 5, after.y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 500, 500);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 500, 500);
    render(&mut app);
    let edge = app.hits.form_area;
    assert!(edge.right() <= 110 && edge.bottom() <= 40, "{edge:?}");

    // A drag that starts elsewhere moves nothing, and reopening centres it again.
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), edge.x + 3, edge.y + 2);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), edge.x, edge.y);
    key(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'o');
    render(&mut app);
    assert_eq!(app.hits.form_area, before);
}

#[test]
fn many_option_names_scroll_around_the_current_one() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    for i in 1..=12 {
        new_options(&mut app, &format!("deploy-{i:02}"));
    }
    let screen = render(&mut app);
    let area = app.hits.form_area;
    assert!(screen.contains("deploy-12") && screen.contains('‹'), "the newest is shown with names hidden before it: {screen}");
    assert!(!screen.contains("deploy-01"), "{screen}");
    assert!(app.hits.form_options.iter().all(|(r, _)| r.right() < area.right()), "a name sticks out of the form");

    // Stepping left keeps the current name in view and brings in the ones at the other side.
    for _ in 0..11 {
        ctrl_code(&mut app, KeyCode::Left);
        let screen = render(&mut app);
        let cur = app.hits.form_options.iter().any(|(_, n)| *n == app.current_options_name());
        assert!(cur, "the current name is not shown: {screen}");
    }
    let screen = render(&mut app);
    assert!(screen.contains("deploy-01") && screen.contains('›') && !screen.contains('‹'), "{screen}");

    // The arrows are clickable and step one name.
    let (r, k) = app.hits.form_arrows.iter().find(|(_, k)| k.code == KeyCode::Right).copied().unwrap();
    assert_eq!(k.code, KeyCode::Right);
    let before = app.current_options_name();
    click(&mut app, r.x, r.y);
    assert_ne!(app.current_options_name(), before);
    assert!(matches!(app.mode, Mode::HostForm(_)), "still open");
}

#[test]
fn a_name_longer_than_the_row_is_still_reachable() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    new_options(&mut app, &"x".repeat(80));
    let screen = render(&mut app);
    assert!(screen.contains("xxxxxxxx"), "{screen}");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Right);
    assert!(matches!(app.mode, Mode::HostForm(_)));
}

#[test]
fn ctrl_r_renames_the_current_named_options() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    ctrl(&mut app, 'r');
    assert!(render(&mut app).contains("cannot be renamed"), "the default options keep their name");
    typed(&mut app, "x"); // the key went to a field, not to a name prompt
    key(&mut app, KeyCode::Backspace);

    new_options(&mut app, "root");
    ctrl(&mut app, 'u');
    typed(&mut app, "root");
    ctrl(&mut app, 'r');
    let screen = render(&mut app);
    assert!(screen.contains("Rename to") && screen.contains("root"), "prefilled with the old name: {screen}");
    for _ in 0..4 {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "admin");
    key(&mut app, KeyCode::Enter);
    ctrl(&mut app, 's');

    let p = &app.cfg.hosts["alpha"];
    assert!(!p.options.contains_key("root"), "the old name is gone");
    assert_eq!(p.options["admin"].user, "root", "the values moved with the name");
}

#[test]
fn a_rename_to_a_taken_name_is_refused_and_esc_cancels_it() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'o');
    new_options(&mut app, "root");
    new_options(&mut app, "deploy");
    ctrl(&mut app, 'r');
    for _ in 0.."deploy".len() {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "root");
    key(&mut app, KeyCode::Enter);
    assert!(render(&mut app).contains("already exist"));
    key(&mut app, KeyCode::Esc); // cancels the rename, not the form
    let screen = render(&mut app);
    assert!(screen.contains("connection options") && !screen.contains("Rename to"), "{screen}");
    ctrl(&mut app, 's');
    let names: Vec<_> = app.cfg.hosts["alpha"].options.keys().cloned().collect();
    assert_eq!(names, ["deploy", "root"]);
}

/// True when the cell at the start of `text` on the screen is drawn bold.
fn bold_at(app: &mut App, text: &str) -> bool {
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let buf = term.backend().buffer().clone();
    for y in 0..buf.area.height {
        let row: Vec<&str> = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        let line = row.concat();
        if let Some(at) = line.find(text) {
            let x = line[..at].chars().count() as u16;
            return buf[(x, y)].modifier.contains(Modifier::BOLD);
        }
    }
    panic!("{text} not on screen");
}

#[test]
fn the_pick_hint_lights_up_only_when_the_host_has_named_options() {
    let (_t, mut app) = app();
    assert!(!app.can_pick_options());
    assert!(!bold_at(&mut app, "^L"), "nothing to pick: the key is dim");
    assert!(bold_at(&mut app, "^O"), "the other keys stay lit");

    app.cfg.hosts.entry("alpha".into()).or_default().options.insert("root".into(), Default::default());
    assert!(app.can_pick_options());
    assert!(bold_at(&mut app, "^L"), "named options exist: the key is lit");

    // Another host has none.
    key(&mut app, KeyCode::Down);
    assert!(!app.can_pick_options());
    assert!(!bold_at(&mut app, "^L"));
}

#[test]
fn the_host_hints_are_dim_while_no_host_is_selected() {
    let (_t, mut app) = app();
    for k in ["^P", "^T", "^E", "^O", "^F"] {
        assert!(bold_at(&mut app, k), "{k} is lit with a host selected");
    }
    typed(&mut app, "alph");
    assert_eq!(app.selected_host(), None);
    for k in ["^P", "^T", "^E", "^O", "^F"] {
        assert!(!bold_at(&mut app, k), "{k} is dim without a selection");
    }
    assert!(bold_at(&mut app, "Enter"), "Enter still connects to the typed text");
    key(&mut app, KeyCode::Down);
    assert!(bold_at(&mut app, "^O"), "an arrow key selects a host and lights the keys");

    let (_t2, mut empty) = app_with(vec![]);
    assert!(!bold_at(&mut empty, "Enter"), "no host and no text: nothing to connect to");
}

#[test]
fn ctrl_t_takes_the_suggestion_first_and_then_moves_through_the_environments() {
    let (_t, mut app) = app_with(vec![host("web-prod-1", "10.0.0.1"), host("alpha", "10.0.0.2")]);
    with_envs(&mut app);
    typed(&mut app, "prod");
    assert_eq!(order(&app), ["web-prod-1"]);
    key(&mut app, KeyCode::Down);
    assert!(render(&mut app).contains("prod?"), "the name matches a pattern, so prod is suggested");

    ctrl(&mut app, 't');
    assert_eq!(app.cfg.hosts["web-prod-1"].env.as_deref(), Some("prod"), "the suggestion is taken");
    let screen = render(&mut app);
    assert!(screen.contains(" PROD ") && !screen.contains("prod?"), "{screen}");

    ctrl(&mut app, 't');
    assert_eq!(app.cfg.hosts["web-prod-1"].env.as_deref(), Some("sit"), "then the next environment in name order");
    let saved = std::fs::read_to_string(app.dir.join("config.toml")).unwrap();
    assert!(saved.contains("env = \"sit\""), "{saved}");

    // `alpha` has no suggestion, so Ctrl-T starts at the first environment.
    app.set_filter("alpha");
    ctrl(&mut app, 't');
    assert_eq!(app.cfg.hosts["alpha"].env.as_deref(), Some("dev"));
}

#[test]
fn a_click_on_the_env_cell_tags_the_host() {
    let (_t, mut app) = app_with(vec![host("web-prod-1", "10.0.0.1")]);
    with_envs(&mut app);
    render(&mut app);
    let list = app.hits.hosts_list;
    let cols = app.hits.cols;
    click(&mut app, list.x + COL_STAR + cols.alias + cols.target + cols.profile + 1, list.y);
    assert_eq!(app.cfg.hosts["web-prod-1"].env.as_deref(), Some("prod"));
}

#[test]
fn the_host_list_sorts_by_environment_with_untagged_hosts_last() {
    let (_t, mut app) = app_with(vec![host("a", "10.0.0.1"), host("b", "10.0.0.2"), host("c", "10.0.0.3"), host("d", "10.0.0.4")]);
    with_envs(&mut app);
    app.cfg.set_env("d", Some("dev"));
    app.cfg.set_env("b", Some("prod"));
    app.cfg.set_env("c", Some("dev"));
    app.cfg.sort = SortKey::Env;
    assert_eq!(order(&app), ["c", "d", "b", "a"], "dev, dev, prod, then untagged");
    app.cfg.sort_reverse = true;
    assert_eq!(order(&app), ["a", "b", "d", "c"]);
}

#[test]
fn a_badge_uses_the_color_of_its_environment() {
    let (_t, mut app) = app_with(vec![host("web1", "10.0.0.1")]);
    with_envs(&mut app);
    app.cfg.set_env("web1", Some("prod"));
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let buf = term.backend().buffer();
    let list = app.hits.hosts_list;
    let x = list.x + COL_STAR + app.hits.cols.alias + app.hits.cols.target + app.hits.cols.profile + 1;
    let cell = &buf[(x, list.y)];
    assert_eq!((cell.bg, cell.fg), (Color::Indexed(1), Color::White), "prod is red with white text");
}

fn open_envs(app: &mut App) {
    while app.tab != Tab::Envs {
        key(app, KeyCode::Tab);
    }
}

#[test]
fn the_envs_tab_starts_empty_and_a_template_name_starts_from_the_template() {
    let (_t, mut app) = app();
    open_envs(&mut app);
    let screen = render(&mut app);
    assert!(screen.contains("No environments yet") && screen.contains("prod"), "{screen}");

    ctrl(&mut app, 'n');
    assert!(render(&mut app).contains("new environment name"));
    typed(&mut app, "prod");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.cfg.envs["prod"].color, "red");
    assert_eq!(app.cfg.envs["prod"].patterns, ["*prod*", "*prd*"]);
    let screen = render(&mut app);
    assert!(screen.contains("PROD") && screen.contains("me@host"), "{screen}");

    // any other name starts blank
    ctrl(&mut app, 'n');
    typed(&mut app, "eu-west");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.cfg.envs["eu-west"], config::Env::new("white", &[]));
    assert_eq!(app.selected_env().as_deref(), Some("eu-west"));
    let saved = std::fs::read_to_string(app.dir.join("config.toml")).unwrap();
    assert!(saved.contains("[envs.eu-west]") && saved.contains("[envs.prod]"), "{saved}");

    ctrl(&mut app, 'n');
    typed(&mut app, "prod");
    key(&mut app, KeyCode::Enter);
    assert!(render(&mut app).contains("environment prod exists"));
    ctrl(&mut app, 'n');
    typed(&mut app, "bad name");
    key(&mut app, KeyCode::Enter);
    assert!(!app.cfg.envs.contains_key("bad name"));
}

#[test]
fn an_environment_is_edited_in_the_form_and_saved_as_you_type() {
    let (_t, mut app) = app();
    open_envs(&mut app);
    ctrl(&mut app, 'n');
    typed(&mut app, "qa");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter); // into the form, on the label
    typed(&mut app, "Quality");
    assert_eq!(app.cfg.envs["qa"].label, "Quality");
    typed(&mut app, "abcdefghijklmnopqrstuvwxyz");
    assert_eq!(app.cfg.envs["qa"].label.chars().count(), config::MAX_LABEL, "the label stops at its longest");
    for _ in 0..config::MAX_LABEL {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "Quality");
    key(&mut app, KeyCode::Down);
    for _ in 0..5 {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "#00aaff");
    assert_eq!(app.cfg.envs["qa"].color, "#00aaff");
    key(&mut app, KeyCode::Down);
    typed(&mut app, "qa-*, *-qa");
    assert_eq!(app.cfg.envs["qa"].patterns, ["qa-*", "*-qa"]);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(!app.cfg.envs["qa"].has(config::FEATURE_BADGE));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert!(!app.cfg.envs["qa"].has(config::FEATURE_TITLE));
    key(&mut app, KeyCode::Char(' '));
    assert!(app.cfg.envs["qa"].has(config::FEATURE_TITLE));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(app.cfg.envs["qa"].has(config::FEATURE_CONFIRM));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(!app.cfg.envs["qa"].guard_active(), "no guarded commands yet");
    key(&mut app, KeyCode::Down);
    typed(&mut app, "rm -r*, shutdown*");
    assert_eq!(app.cfg.envs["qa"].guard, ["rm -r*", "shutdown*"], "commands are split at commas only");
    assert!(app.cfg.envs["qa"].guard_active());

    app.cfg.envs.get_mut("qa").unwrap().color = "pink".into();
    assert!(render(&mut app).contains("not a color"));
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.env_focus, envs::EnvFocus::List);
    assert_eq!(app.tab, Tab::Envs);
}

#[test]
fn an_environment_is_copied_renamed_and_deleted_and_the_hosts_follow() {
    let (_t, mut app) = app_with(vec![host("web-prod-1", "10.0.0.1"), host("alpha", "10.0.0.2")]);
    with_envs(&mut app);
    app.cfg.set_env("alpha", Some("prod"));
    open_envs(&mut app);
    app.env_state.select(app.env_names().iter().position(|n| n == "prod"));
    let screen = render(&mut app);
    assert!(screen.contains("tagged hosts") && screen.contains("alpha"), "{screen}");
    assert!(screen.contains("matching hosts") && screen.contains("not tagged yet"), "{screen}");
    assert!(screen.contains("web-prod-1"), "a host that only matches the patterns is listed too");

    ctrl(&mut app, 'y');
    assert!(render(&mut app).contains("copy of environment prod as"));
    key(&mut app, KeyCode::Enter); // prod-copy
    assert_eq!(app.cfg.envs["prod-copy"], app.cfg.envs["prod"]);

    app.env_state.select(app.env_names().iter().position(|n| n == "prod"));
    ctrl(&mut app, 'r');
    for _ in 0..4 {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "live");
    key(&mut app, KeyCode::Enter);
    assert!(!app.cfg.envs.contains_key("prod") && app.cfg.envs.contains_key("live"));
    assert_eq!(app.cfg.hosts["alpha"].env.as_deref(), Some("live"));

    ctrl(&mut app, 'd');
    assert!(render(&mut app).contains("Delete environment live?"));
    key(&mut app, KeyCode::Char('n'));
    assert!(app.cfg.envs.contains_key("live"), "anything but y cancels");
    ctrl(&mut app, 'd');
    key(&mut app, KeyCode::Char('y'));
    assert!(!app.cfg.envs.contains_key("live"));
    assert_eq!(app.cfg.hosts["alpha"].env, None, "hosts lose a deleted environment");
}

#[test]
fn the_mouse_picks_an_environment_and_a_form_row() {
    let (_t, mut app) = app();
    with_envs(&mut app);
    open_envs(&mut app);
    render(&mut app);
    let (list, fields) = (app.hits.env_list, app.hits.env_fields);
    click(&mut app, list.x + 2, list.y + 1);
    assert_eq!(app.env_state.selected(), Some(1));
    let name = app.selected_env().unwrap();
    assert!(app.cfg.envs[&name].has(config::FEATURE_BADGE));
    click(&mut app, fields.x + 2, fields.y + 3); // the name of the badge switch
    assert_eq!(app.env_focus, envs::EnvFocus::Fields);
    assert_eq!(app.env_field, 3);
    assert!(app.cfg.envs[&name].has(config::FEATURE_BADGE), "the name does not switch");
    click(&mut app, fields.x + 25, fields.y + 3); // the text after the checkbox
    assert!(app.cfg.envs[&name].has(config::FEATURE_BADGE), "nor does the description");
    click(&mut app, fields.x + 19, fields.y + 3); // the checkbox
    assert!(!app.cfg.envs[&name].has(config::FEATURE_BADGE));
    click(&mut app, fields.x + 2, fields.y + 1);
    assert_eq!(app.env_field, 1);
}

#[test]
fn ctrl_t_without_any_environment_says_where_to_make_one() {
    let (_t, mut app) = app();
    ctrl(&mut app, 't');
    assert!(render(&mut app).contains("Envs tab"));
    assert_eq!(app.cfg.hosts.get("alpha").and_then(|h| h.env.clone()), None);
}

#[test]
fn the_list_pages_use_ctrl_keys_and_plain_letters_do_nothing() {
    let (_tmp, mut app) = app();
    with_envs(&mut app);
    for tab in [Tab::Snippets, Tab::Profiles, Tab::Envs] {
        app.switch_tab(tab);
        for c in ['n', 'c', 'd', 'r', 'e', 'y', '*'] {
            key(&mut app, KeyCode::Char(c));
            assert!(matches!(app.mode, Mode::Normal), "plain {c} must not act on {tab:?}");
        }
        ctrl(&mut app, 'n');
        assert!(matches!(app.mode, Mode::Input(..)), "Ctrl-N creates on {tab:?}");
        key(&mut app, KeyCode::Esc);
    }
}

#[test]
fn the_hosts_footer_says_what_esc_does_with_and_without_a_search() {
    let (_t, mut app) = app();
    assert!(squash(&render(&mut app)).contains("Esc quit"));
    typed(&mut app, "alp");
    let typing = squash(&render(&mut app));
    assert!(typing.contains("Esc clear") && !typing.contains("Esc quit") && typing.contains("F2"), "{typing}");
    key(&mut app, KeyCode::Esc);
    assert!(squash(&render(&mut app)).contains("Esc quit"), "an empty search quits again");
}

#[test]
fn the_footer_shows_tab_on_every_page_and_esc_goes_back_one_pane_in_profiles() {
    let (_t, mut app) = app();
    let hosts = render(&mut app);
    assert!(hosts.contains("Tab next") && hosts.contains("^S/R sort") && hosts.contains("Esc quit") && hosts.contains("F2"), "{hosts}");
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right);
    assert_eq!(app.prof_focus, ProfFocus::Prompt);
    assert!(render(&mut app).contains("←/Esc back"));
    key(&mut app, KeyCode::Right);
    assert_eq!(app.prof_focus, ProfFocus::Snippets);
    assert!(render(&mut app).contains("←/Esc back"));
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.prof_focus, ProfFocus::Prompt, "Esc goes back one pane, like Left");
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.prof_focus, ProfFocus::List);
}

#[test]
fn likely_jump_hosts_come_first_in_the_picker() {
    let (_t, mut a) = app();
    let entry = |alias: &str| HostEntry { alias: alias.into(), hostname: None, user: None, port: None, source: a.hosts[0].source.clone(), plugin_args: Vec::new(), info: Default::default() };
    a.hosts = vec![entry("db1"), entry("app"), entry("edge-bastion"), entry("hub"), entry("web")];
    // `hub` is not named like a jump host, but another host already goes through it.
    a.cfg.hosts.entry("web".into()).or_default().options.insert("via".into(), config::ConnOptions { jump: "me@hub:22".into(), ..Default::default() });
    ctrl(&mut a, 'o');
    for _ in 0..3 {
        key(&mut a, KeyCode::Down);
    }
    ctrl(&mut a, 'k');
    render(&mut a);
    let names: Vec<String> = a.hits.form_keylist.iter().map(|(_, n)| n.clone()).collect();
    let this = a.selected_host().map(|i| a.hosts[i].alias.clone()).unwrap();
    let rest = ["app", "db1", "web"].into_iter().filter(|n| *n != this);
    let want: Vec<&str> = ["hub", "edge-bastion"].into_iter().filter(|n| *n != this).chain(rest).collect();
    assert_eq!(names, want);
}

#[test]
fn wheel_over_the_prompt_pane_does_nothing_until_it_has_focus() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    assert_eq!(app.prof_focus, ProfFocus::List);
    let l = app.hits.prompt_list;
    let row = app.prompt_cursor_row();
    let before = squash(&render(&mut app));
    wheel(&mut app, l.x + 8, l.y + 1, true);
    assert_eq!(app.prompt_cursor_row(), row);
    assert_eq!(squash(&render(&mut app)), before);
    key(&mut app, KeyCode::Right);
    wheel(&mut app, l.x + 8, l.y + 1, true);
    assert_eq!(app.prompt_cursor_row(), row - 1);
}

#[test]
fn double_clicking_a_prompt_snippet_opens_it_in_the_snippets_tab() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "mine.prompt", "export PS1='mine> '
").unwrap();
    app.reload_snippets(None);
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    let l = app.hits.prompt_list;
    let row = app.theme_names().iter().position(|n| n == "mine.prompt").unwrap() + 1;
    app.prof_focus = ProfFocus::Prompt;
    app.prompt_cursor = Some(("default".into(), row)); // scrolls the list down to it
    render(&mut app);
    let y = l.y + (row - app.prompt_state.offset()) as u16;
    click(&mut app, l.x + 8, y);
    assert_eq!(app.tab, Tab::Profiles, "one click only previews");
    click(&mut app, l.x + 8, y);
    assert_eq!(app.tab, Tab::Snippets);
    assert_eq!(app.selected_snippet().as_deref(), Some("mine.prompt"));
    assert_eq!(app.editor_name.as_deref(), Some("mine.prompt"));
}

#[test]
fn double_clicking_a_built_in_prompt_stays_on_the_profiles_page() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    render(&mut app);
    let l = app.hits.prompt_list;
    click(&mut app, l.x + 8, l.y + 1);
    click(&mut app, l.x + 8, l.y + 1);
    assert_eq!(app.tab, Tab::Profiles);
}

#[test]
fn the_host_popup_turns_a_snippet_of_the_profile_off_for_that_host() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'e');
    let rows = app.grid_items();
    let at = rows.iter().position(|n| n == "20-aliases").unwrap();
    for _ in 0..at {
        key(&mut app, KeyCode::Down);
    }
    assert!(squash(&render(&mut app)).contains("[x] 20-aliases"));
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.cfg.host_without("alpha"), ["20-aliases"]);
    assert!(app.cfg.host_snippets("alpha").is_empty(), "it is not an extra");
    assert!(squash(&render(&mut app)).contains("[ ] 20-aliases"));
    assert_eq!(Config::load(&app.dir).unwrap().host_without("alpha"), ["20-aliases"]);
    key(&mut app, KeyCode::Esc);
    assert!(render(&mut app).contains("default-1"), "the profile column shows it");
    assert!(app.cfg.host_without("beta").is_empty());
    ctrl(&mut app, 'e');
    for _ in 0..at {
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Char(' '));
    assert!(app.cfg.host_without("alpha").is_empty(), "a second press turns it back on");
}

#[test]
fn a_long_snippet_list_scrolls_inside_a_popup_of_limited_height() {
    let (_t, mut app) = app();
    for i in 0..40 {
        config::write_snippet(&app.dir, &format!("zz-{i:02}"), "x").unwrap();
    }
    app.reload_snippets(None);
    ctrl(&mut app, 'e');
    render(&mut app);
    let list = app.hits.popup_list;
    assert!(list.height <= 14, "{list:?}");
    for _ in 0..30 {
        key(&mut app, KeyCode::Down);
    }
    let screen = render(&mut app);
    assert!(app.host_chk.offset() > 0, "the list scrolled");
    assert!(screen.contains("Snippets for this host"));
}

#[test]
fn the_extras_popup_moves_when_its_title_bar_is_dragged() {
    let (_t, mut app) = app();
    ctrl(&mut app, 'e');
    render(&mut app);
    let before = app.hits.extras_area;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), before.x + 4, before.y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), before.x + 9, before.y + 3);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), before.x + 9, before.y + 3);
    render(&mut app);
    let after = app.hits.extras_area;
    assert_eq!((after.x, after.y), (before.x + 5, before.y + 3));
    assert!(matches!(app.mode, Mode::HostSnippets(_)), "a drag on the title does not close it");
    let list = app.hits.popup_list;
    click(&mut app, list.x + 2, list.y);
    assert!(!app.cfg.host_snippets("alpha").is_empty() || !app.cfg.host_without("alpha").is_empty(), "rows still click after the move");
    key(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'e');
    render(&mut app);
    assert_eq!(app.hits.extras_area, before, "centred again on reopening");
}

#[test]
fn the_profiles_page_shows_the_description_of_the_snippet_under_the_cursor() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "01-first", "---\ndescription: The first one\n---\nx=1\n").unwrap();
    config::write_snippet(&app.dir, "02-second", "# A comment line\nx=2\n").unwrap();
    config::write_snippet(&app.dir, "03-third", "x=3\n").unwrap();
    app.reload_snippets(None);
    app.switch_tab(Tab::Profiles);
    app.prof_focus = ProfFocus::Snippets;
    let at = |app: &App, n: &str| app.grid_items().iter().position(|s| s == n).unwrap();
    let i = at(&app, "01-first");
    app.chk_state.select(Some(i));
    let screen = squash(&render(&mut app));
    assert!(screen.contains("The first one") && !screen.contains("---"), "{screen}");
    let i = at(&app, "02-second");
    app.chk_state.select(Some(i));
    assert!(squash(&render(&mut app)).contains("A comment line"));
    let i = at(&app, "03-third");
    app.chk_state.select(Some(i));
    let screen = squash(&render(&mut app));
    assert!(!screen.contains("A comment line") && !screen.contains("The first one"), "{screen}");
    let i = at(&app, "01-first");
    app.chk_state.select(Some(i));
    app.prof_focus = ProfFocus::List;
    assert!(!squash(&render(&mut app)).contains("The first one"), "only while the Snippets box has focus");
}

#[test]
fn the_search_box_cursor_moves_and_edits_in_the_middle() {
    let (_t, mut app) = app();
    typed(&mut app, "alha");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    typed(&mut app, "p");
    assert_eq!(app.filter_text(), "alpha");
    assert!(squash(&render(&mut app)).contains("> alpha"), "no mark is drawn into the text");
    assert_eq!(app.filter.col, 3);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.filter_text(), "alha");
    key(&mut app, KeyCode::Delete);
    assert_eq!(app.filter_text(), "ala");
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Right); // stops at the end
    typed(&mut app, "x");
    assert_eq!(app.filter_text(), "alax");
    key(&mut app, KeyCode::Delete); // nothing after the cursor
    assert_eq!(app.filter_text(), "alax");
    for _ in 0..9 {
        key(&mut app, KeyCode::Left); // stops at the start
    }
    key(&mut app, KeyCode::Backspace); // nothing before the cursor
    assert_eq!(app.filter_text(), "alax");
    key(&mut app, KeyCode::Esc);
    assert!(app.filter_text().is_empty());
    typed(&mut app, "b");
    assert_eq!(app.filter_text(), "b", "the cursor starts again at the front of an empty box");
}

#[test]
fn the_search_box_edits_whole_characters_and_a_click_places_the_cursor() {
    let (_t, mut app) = app();
    typed(&mut app, "aéb");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.filter_text(), "ab");
    typed(&mut app, "é");
    assert_eq!(app.filter_text(), "aéb");
    render(&mut app);
    let s = app.hits.search;
    click(&mut app, s.x + 3, s.y); // before the first character
    typed(&mut app, "1");
    assert_eq!(app.filter_text(), "1aéb");
    click(&mut app, s.x + 60, s.y); // far right: the end
    typed(&mut app, "2");
    assert_eq!(app.filter_text(), "1aéb2");
    click(&mut app, s.x + 3 + 2, s.y); // after "1a"
    typed(&mut app, "-");
    assert_eq!(app.filter_text(), "1a-éb2");
}

#[test]
fn the_search_box_uses_the_terminal_cursor_and_leaves_the_text_alone() {
    let (_t, mut app) = app();
    typed(&mut app, "alpha");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let s = app.hits.search;
    assert_eq!(term.get_cursor_position().unwrap(), (s.x + 3 + 3, s.y).into());
    let row: String = (s.x..s.x + 12).map(|x| term.backend().buffer()[(x, s.y)].symbol().to_string()).collect();
    assert_eq!(row, " > alpha    ", "no gap where the cursor is");
}

#[test]
fn the_search_box_colors_the_user_and_ssh_options() {
    let (_t, mut app) = app();
    typed(&mut app, "root@web -p 22");
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let s = app.hits.search;
    let style = |col: u16| term.backend().buffer()[(s.x + 3 + col, s.y)].style().fg;
    assert_eq!(style(0), Some(Color::Cyan), "the user");
    assert_eq!(style(4), Some(Color::Red), "the @");
    assert_eq!(style(9), Some(Color::Magenta), "the option");
    assert_eq!(style(12), Some(Color::Yellow), "the number");
}

#[test]
fn the_search_terms_are_marked_in_the_host_list() {
    let (_t, mut app) = app();
    typed(&mut app, "lph");
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let list = app.hits.hosts_list;
    let first = list.x + hosts::COL_STAR;
    let cell = |col: u16| term.backend().buffer()[(first + col, list.y)].clone();
    assert_eq!(cell(0).symbol(), "a");
    assert_ne!(cell(0).style().fg, Some(Color::Yellow), "the first letter was not typed");
    for col in 1..=3 {
        assert_eq!(cell(col).style().fg, Some(Color::Yellow), "{}", cell(col).symbol());
    }
    assert_ne!(cell(4).style().fg, Some(Color::Yellow));
}

#[test]
fn an_empty_search_marks_nothing_and_fuzzy_positions_are_the_first_matches() {
    assert_eq!(hosts::fuzzy_positions("", "alpha"), Some(vec![]));
    assert_eq!(hosts::fuzzy_positions("lph", "Alpha"), Some(vec![1, 2, 3]));
    assert_eq!(hosts::fuzzy_positions("aa", "alpha"), Some(vec![0, 4]));
    assert_eq!(hosts::fuzzy_positions("zz", "alpha"), None);
    assert_eq!(hosts::fuzzy_positions("É", "café"), Some(vec![3]));
    assert_eq!(hosts::fuzzy_positions("kafka", "kmax-k-kafka"), Some(vec![7, 8, 9, 10, 11]), "a whole run beats the first letters");
    let (_t, mut app) = app();
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let list = app.hits.hosts_list;
    let buf = term.backend().buffer();
    assert!((list.x..list.right()).all(|x| buf[(x, list.y)].style().fg != Some(Color::Yellow) || x < list.x + hosts::COL_STAR));
}

#[test]
fn an_environment_that_confirms_asks_before_connecting_and_others_do_not() {
    let (_t, mut app) = app();
    app.cfg.add_env("live", config::Env { features: vec![config::FEATURE_CONFIRM.to_string()], ..config::Env::new("red", &[]) }).unwrap();
    app.cfg.add_env("qa", config::Env::new("blue", &[])).unwrap();
    app.cfg.set_env("beta", Some("live"));
    app.cfg.set_env("alpha", Some("qa"));

    typed(&mut app, "alp");
    render(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pending_connect, Some(vec!["alpha".to_string()]), "qa does not ask");

    app.pending_connect = None;
    app.set_filter("");
    typed(&mut app, "beta");
    render(&mut app);
    key(&mut app, KeyCode::Enter);
    assert!(app.pending_connect.is_none(), "waits for the answer");
    assert!(squash(&render(&mut app)).contains("Connect to beta (LIVE)? (y/N)"));
    key(&mut app, KeyCode::Enter);
    assert!(app.pending_connect.is_none(), "anything but y cancels");
    assert!(matches!(app.mode, Mode::Normal));

    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(app.pending_connect, Some(vec!["beta".to_string()]));
}

#[test]
fn connecting_with_saved_options_asks_too() {
    let (_t, mut app) = app();
    app.cfg.add_env("live", config::Env { features: vec![config::FEATURE_CONFIRM.to_string()], ..config::Env::new("red", &[]) }).unwrap();
    app.cfg.set_env("alpha", Some("live"));
    app.connect_with_options("alpha", None);
    assert!(app.pending_connect.is_none());
    assert!(matches!(app.mode, Mode::Confirm(Pending::Connect(_))));
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(app.pending_connect, Some(vec!["alpha".to_string()]));
}

#[test]
fn the_cursor_moves_in_a_text_row_of_the_environment_form() {
    let (_t, mut app) = app();
    open_envs(&mut app);
    ctrl(&mut app, 'n');
    typed(&mut app, "qa");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter); // into the form, on the label
    typed(&mut app, "ACE");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    typed(&mut app, "B");
    assert_eq!(app.cfg.envs["qa"].label, "ABCE", "typed in the middle");
    key(&mut app, KeyCode::Right);
    typed(&mut app, "D");
    assert_eq!(app.cfg.envs["qa"].label, "ABCDE");
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Delete);
    assert_eq!(app.cfg.envs["qa"].label, "BCDE", "Delete removes the character after the cursor");
    key(&mut app, KeyCode::End);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.cfg.envs["qa"].label, "BCD");
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.cfg.envs["qa"].label, "BCD", "nothing before the first character");
    // the arrows stay in the row and Esc leaves the form
    assert_eq!(app.env_focus, envs::EnvFocus::Fields);
    // a label that is full still lets a character be replaced
    key(&mut app, KeyCode::End);
    for _ in 0..20 {
        key(&mut app, KeyCode::Char('x'));
    }
    assert_eq!(app.cfg.envs["qa"].label.chars().count(), config::MAX_LABEL);
    key(&mut app, KeyCode::Backspace);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Char('Z'));
    assert!(app.cfg.envs["qa"].label.contains('Z'), "{}", app.cfg.envs["qa"].label);
}

#[test]
fn a_prompt_snippet_can_say_it_needs_a_nerd_font() {
    let (_t, mut app) = app();
    let theme = |app: &mut App, name: &str, text: &str| {
        config::write_snippet(&app.dir, name, text).unwrap();
        app.reload_snippets(None);
        app.switch_tab(Tab::Profiles);
        key(app, KeyCode::Right);
        let row = app.theme_names().iter().position(|n| n == name).unwrap() + 1;
        app.prompt_cursor = Some(("default".into(), row));
        render(app)
    };
    let plain = theme(&mut app, "a.prompt", "export PS1='> '\n");
    assert!(!plain.contains("Requires Nerd Font"), "{plain}");
    let says = theme(&mut app, "b.prompt", "---\nnerd-font: yes\n---\nexport PS1='> '\n");
    assert!(says.contains("Requires Nerd Font"), "{says}");
    let denies = theme(&mut app, "c.prompt", "---\nnerd-font: no\n---\nexport PS1='\u{e0b0} '\n");
    assert!(!denies.contains("Requires Nerd Font"), "{denies}");
}

#[test]
fn the_preview_says_when_a_theme_needs_a_nerd_font() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right); // focus the prompt picker
    assert!(!squash(&render(&mut app)).contains("Requires Nerd Font"), "fino draws no symbols");
    let row = app.theme_names().iter().position(|n| n == "paradox").unwrap() + 1;
    for _ in app.prompt_cursor_row()..row {
        key(&mut app, KeyCode::Down); // paradox is a powerline theme
    }
    let screen = render(&mut app);
    assert!(screen.contains("Requires Nerd Font"), "{screen}");
    assert!(screen.contains("https://github.com/ryanoasis/nerd-fonts#patched-fonts"), "the link is whole at 110 columns: {screen}");
}

#[test]
fn space_adds_a_theme_to_sx_theme_and_enter_still_uses_it() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right); // focus the prompt picker
    key(&mut app, KeyCode::Down); // fino -> the next theme, only a preview
    let names = app.theme_names();
    let next = names[names.iter().position(|n| n == prompt::DEFAULT_THEME).unwrap() + 1].as_str();
    let listed = |app: &App| app.cfg.profiles["default"].themes.clone();
    assert!(listed(&app).is_empty(), "no theme is listed by default");
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(listed(&app), [next]);
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(prompt::DEFAULT_THEME), "Space does not apply it");
    assert!(squash(&render(&mut app)).contains(&format!("[x] {next}")));
    assert!(render(&mut app).contains("(•) use [x] sx-theme"), "the Prompt box explains its two marks");
    assert_eq!(Config::load(&app.dir).unwrap(), app.cfg);
    key(&mut app, KeyCode::Char(' '));
    assert!(listed(&app).is_empty(), "Space again removes it");
    key(&mut app, KeyCode::Up); // back on the profile's own theme
    key(&mut app, KeyCode::Char(' '));
    assert!(listed(&app).is_empty(), "the profile's own theme is always sent, so it is not listed");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(prompt_of(&app, "default").as_deref(), Some(next), "Enter uses it");
}

#[test]
fn leaving_the_prompt_pane_or_the_page_drops_an_unapplied_preview() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Down); // a preview of the theme after fino
    assert!(render(&mut app).contains("Enter to use it"));
    key(&mut app, KeyCode::Left); // back to the profile list
    assert!(!render(&mut app).contains("Enter to use it"), "the preview shows the theme in use again");
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Down);
    app.switch_tab(Tab::Snippets);
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right);
    assert!(!render(&mut app).contains("Enter to use it"), "coming back starts on the theme in use");
}

#[test]
fn the_prompt_preview_of_a_snippet_leaves_out_its_front_matter() {
    let (_t, mut app) = app();
    config::write_snippet(&app.dir, "p.prompt", "---\nnerd-font: yes\n---\n\\u@\\h> \n").unwrap();
    app.reload_snippets(Some("p.prompt"));
    app.switch_tab(Tab::Snippets);
    let screen = render(&mut app);
    let preview = screen.split("Prompt preview").nth(1).expect("a preview");
    assert!(preview.contains("you@server>") && !preview.contains("nerd-font") && !preview.contains("---"), "{screen}");
}

#[test]
fn copying_a_nerd_font_theme_with_ctrl_e_says_so_in_its_front_matter() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right);
    app.set_prompt_index(app.theme_names().iter().position(|n| n == "paradox").unwrap() + 1);
    ctrl(&mut app, 'e');
    assert_eq!(app.editor_name.as_deref(), Some("paradox.prompt"));
    let copy = config::read_snippet(&app.dir, "paradox.prompt").unwrap();
    assert!(copy.starts_with("---\nnerd-font: yes\n---\n"), "{copy}");
    assert_eq!(config::snippet_meta(&app.dir, "paradox.prompt").nerd_font, Some(true));
    assert_eq!(config::theme_ps1(&app.dir, "paradox.prompt"), config::theme_ps1(&app.dir, "paradox"), "the prompt itself is the same");
    // a theme without symbols is copied as it was
    app.switch_tab(Tab::Profiles);
    key(&mut app, KeyCode::Right);
    app.set_prompt_index(app.theme_names().iter().position(|n| n == "fino").unwrap() + 1);
    ctrl(&mut app, 'e');
    assert!(!config::read_snippet(&app.dir, "fino.prompt").unwrap().starts_with("---"));
}

fn plugin_host(alias: &str) -> HostEntry {
    HostEntry {
        alias: alias.into(),
        hostname: Some("10.0.0.9".into()),
        user: Some("deploy".into()),
        port: Some("2222".into()),
        source: Source::Plugin("inv".into()),
        plugin_args: ["-o", "HostName=10.0.0.9", "-l", "deploy", "-p", "2222"].map(String::from).to_vec(),
        info: Default::default(),
    }
}

#[test]
fn a_snippet_that_a_plugin_forces_for_a_host_cannot_be_toggled() {
    let (_t, mut a) = app();
    let alias = a.hosts[0].alias.clone();
    a.cfg.enforced.insert(alias.clone(), crate::config::Enforced { snippets: vec!["20-aliases".into()], ..Default::default() });
    ctrl(&mut a, 'e');
    let at = a.grid_items().iter().position(|n| n == "20-aliases").unwrap();
    a.host_chk.select(Some(at));
    key(&mut a, KeyCode::Char(' '));
    assert!(a.cfg.host_without(&alias).is_empty() && a.cfg.host_snippets(&alias).is_empty());
    assert!(a.shown_status().is_some_and(|(m, bad)| *bad && m.contains("set by a plugin")), "{:?}", a.shown_status());
    assert!(squash(&render(&mut a)).contains("[x] 20-aliases"));
}

#[test]
fn a_tab_under_the_mouse_is_underlined() {
    let (_t, mut a) = app();
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| a.draw(f)).unwrap();
    let r = a.hits.tabs[1];
    let underlined = |term: &Terminal<TestBackend>, x: u16, y: u16| term.backend().buffer()[(x, y)].modifier.contains(Modifier::UNDERLINED);
    assert!(!underlined(&term, r.x + 1, r.y));
    a.on_event(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE }));
    term.draw(|f| a.draw(f)).unwrap();
    assert!(underlined(&term, r.x + 1, r.y));
    assert!(!underlined(&term, a.hits.tabs[0].x + 1, r.y));
    a.on_event(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: 0, row: 20, modifiers: KeyModifiers::NONE }));
    term.draw(|f| a.draw(f)).unwrap();
    assert!(!underlined(&term, r.x + 1, r.y));
}

#[test]
fn the_profile_and_the_environment_of_a_plugin_host_cannot_be_changed_in_the_list() {
    let mut web = plugin_host("web1");
    web.info.profile = Some("minimal".into());
    web.info.env = Some("prod".into());
    let (_t, mut app) = app_with(vec![web]);
    app.cfg.add_env("prod", crate::config::Env::new("red", &[])).unwrap();
    app.cfg.add_env("dev", crate::config::Env::new("green", &[])).unwrap();
    app.cfg.profiles.insert("minimal".into(), Default::default());
    app.cfg.enforce(&app.hosts);
    assert_eq!(app.cfg.profile_for("web1"), Some("minimal"));
    ctrl(&mut app, 'p');
    assert_eq!(app.cfg.profile_for("web1"), Some("minimal"));
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("set by a plugin")), "{:?}", app.shown_status());
    ctrl(&mut app, 't');
    assert_eq!(app.cfg.env_of("web1").map(|(n, _)| n), Some("prod"));
    assert!(app.cfg.hosts.get("web1").is_none_or(|h| h.env.is_none()), "the tag of the user is not touched");
}

#[test]
fn a_plugin_host_is_shown_with_the_plugin_as_its_source_and_connects_with_its_own_arguments() {
    let (_t, mut app) = app_with(vec![host("alpha", "10.0.0.1"), plugin_host("web1")]);
    let screen = render(&mut app);
    assert!(screen.contains("web1") && screen.contains("inv"), "{screen}");
    assert_eq!(app.connect_args(1, None), ["-o", "HostName=10.0.0.9", "-l", "deploy", "-p", "2222", "web1"]);
    assert_eq!(app.connect_args(0, None), ["alpha"], "a host from ssh config is run as it is");
}

#[test]
fn the_hosts_from_a_background_refresh_replace_the_list_and_keep_the_selection() {
    let (_t, mut app) = app();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(home.path().join(".ssh/config"), "Host alpha
Host beta
Host gamma
").unwrap();
    app.home = Some(home.path().to_path_buf());
    key(&mut app, KeyCode::Down);
    assert_eq!(app.hosts[app.selected_host().unwrap()].alias, "beta");
    let (tx, rx) = std::sync::mpsc::channel();
    app.plugin_rx = Some(rx);
    app.poll_plugins();
    assert!(app.plugin_rx.is_some(), "nothing has come yet");
    let refreshed =
        crate::plugin::hosts::Refreshed { results: vec![("inv".to_string(), Err("the plugin did not answer in time".to_string()))], ..Default::default() };
    tx.send(refreshed).unwrap();
    app.poll_plugins();
    assert!(app.plugin_rx.is_none());
    assert_eq!(app.hosts[app.selected_host().unwrap()].alias, "beta", "the selected host stays selected");
    let (shown, is_error) = app.shown_status().cloned().unwrap();
    assert!(is_error && shown.contains("plugin inv") && shown.contains("in time"), "{shown}");
}

#[test]
fn an_empty_host_list_does_not_say_where_it_looked() {
    let (_t, mut app) = app_with(Vec::new());
    let screen = squash(&render(&mut app));
    assert!(screen.contains("No hosts to show. Type a host and press Enter."), "{screen}");
    assert!(!screen.contains("known_hosts"), "a plugin can empty the list, so the message names no file");
}

#[test]
fn a_plugin_host_has_a_mark_in_the_source_column() {
    let mut from_plugin = host("web1", "10.0.0.9");
    from_plugin.source = Source::Plugin("inventory".to_string());
    let (_t, mut app) = app_with(vec![host("alpha", "10.0.0.1"), from_plugin]);
    let screen = render(&mut app);
    let line = |name: &str| screen.lines().find(|l| l.contains(name)).unwrap().to_string();
    assert!(line("web1").contains("⊕ inventory"), "{}", line("web1"));
    assert!(!line("alpha").contains('⊕'), "a file host has no mark");
}

fn with_plugin_snippet() -> (tempfile::TempDir, App) {
    let (t, mut app) = app();
    let item = crate::plugin::proto::SnippetItem { name: "deploy".into(), content: "echo from-the-plugin\n".into() };
    crate::plugin::content::store(&app.dir, "inv", crate::plugin::content::Content { snippets: vec![item], ..Default::default() }).unwrap();
    app.reload_snippets(Some("inv/deploy"));
    app.switch_tab(Tab::Snippets);
    (t, app)
}

#[test]
fn a_plugin_snippet_is_shown_read_only_and_cannot_be_edited_or_deleted() {
    let (_t, mut app) = with_plugin_snippet();
    assert_eq!(app.editor_name.as_deref(), Some("inv/deploy"));
    let screen = render(&mut app);
    assert!(screen.contains("inv/deploy (read-only, from a plugin)") && screen.contains("echo from-the-plugin"), "{screen}");
    key(&mut app, KeyCode::Enter);
    assert!(!app.editor_focus, "Enter does not open it for editing");
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("read-only") && m.contains("inv")));
    let ed = app.hits.editor;
    click(&mut app, ed.x + 1, ed.y);
    assert!(!app.editor_focus, "a click in the text does not either");
    ctrl(&mut app, 'd');
    assert!(matches!(app.mode, Mode::Normal), "no question to delete it");
    assert!(app.shown_status().is_some_and(|(m, _)| m.contains("plugin")));
    assert!(config::list_snippets(&app.dir).contains(&"inv/deploy".to_string()));
}

#[test]
fn a_plugin_snippet_is_copied_to_a_name_of_the_user() {
    let (_t, mut app) = with_plugin_snippet();
    ctrl(&mut app, 'y');
    assert!(matches!(&app.mode, Mode::Input(InputKind::DuplicateSnippet(f), b) if f == "inv/deploy" && b == "deploy-copy"));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.editor_name.as_deref(), Some("deploy-copy"));
    assert_eq!(config::read_snippet(&app.dir, "deploy-copy").unwrap(), "echo from-the-plugin\n");
    key(&mut app, KeyCode::Enter);
    assert!(app.editor_focus, "the copy can be edited");
    assert!(config::list_snippets(&app.dir).contains(&"inv/deploy".to_string()), "the original stays");
}

#[test]
fn the_search_also_matches_the_tags_and_the_meta_values_of_a_host() {
    let (_t, mut app) = app();
    app.hosts[1].info.tags = vec!["Database".into(), "eu-west".into()];
    app.hosts[2].info.meta.insert("owner".into(), "Payments Team".into());
    assert_eq!(order(&app), ["alpha", "beta", "gamma"]);
    typed(&mut app, "database");
    assert_eq!(order(&app), ["beta"], "a tag, without regard to case");
    for _ in 0.."database".len() {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "payments");
    assert_eq!(order(&app), ["gamma"], "the value of a meta entry");
    for _ in 0.."payments".len() {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "owner");
    assert!(order(&app).is_empty(), "the key of a meta entry is not searched");
}

#[test]
fn the_tags_and_meta_of_the_selected_host_show_in_one_line_and_add_no_column() {
    let (_t, mut app) = app();
    let plain = render(&mut app);
    assert!(!plain.contains("eu-west"));
    app.hosts[0].info.tags = vec!["web".into(), "eu-west".into()];
    app.hosts[0].info.meta.insert("id".into(), "i-42".into());
    app.hosts[1].info.tags = vec!["database".into()];
    let first = render(&mut app);
    assert!(first.contains("web, eu-west") && first.contains("id=i-42"), "{first}");
    assert!(!first.contains("database"), "only the selected host");
    key(&mut app, KeyCode::Down);
    let second = render(&mut app);
    assert!(second.contains("database") && !second.contains("eu-west"), "{second}");
    key(&mut app, KeyCode::Down);
    assert!(!render(&mut app).contains("database"), "a host with no tags shows an empty line");
    let header = |s: &str| s.lines().find(|l| l.contains("source")).unwrap_or_default().to_string();
    assert_eq!(header(&plain), header(&first), "the columns are the same");
}

/// The Plugins tab with a plugin called `mock` that is off. The mock plugin stands for every plugin.
fn with_plugins() -> (tempfile::TempDir, App) {
    let (t, mut app) = app();
    app.plug_mock = Some("ok".into());
    app.switch_tab(Tab::Plugins);
    for name in ["mock", "other"] {
        crate::plugin::cmd::add(&mut app.cfg, name, vec!["some-command".into(), "--flag".into()]).unwrap();
    }
    app.cfg.save(&app.dir).unwrap();
    app.plug_state.select(Some(0));
    (t, app)
}

#[test]
fn the_plugin_list_has_a_header_and_a_transport_column() {
    let (_t, mut app) = with_plugins();
    app.cfg.plugins.get_mut("other").unwrap().command.clear();
    app.cfg.plugins.get_mut("other").unwrap().url = Some("ws://127.0.0.1:8765".into());
    let screen = squash(&render(&mut app));
    assert!(screen.contains("# name state transport offers command or url"), "{screen}");
    assert!(screen.contains("mock off stdio") && screen.contains("other off websocket"), "{screen}");
    // A click on the first row still selects the first plugin.
    let r = app.hits.plug_list;
    click(&mut app, r.x + 2, r.y + 1);
    assert_eq!(app.selected_plugin().as_deref(), Some("other"));
    click(&mut app, r.x + 2, r.y);
    assert_eq!(app.selected_plugin().as_deref(), Some("mock"));
}

#[test]
fn the_plugins_tab_starts_empty_and_a_plugin_is_added_off() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Plugins);
    let screen = render(&mut app);
    assert!(screen.contains("No plugins yet"), "{screen}");
    app.plug_mock = Some("namespaced".into());
    ctrl(&mut app, 'n');
    let screen = render(&mut app);
    assert!(matches!(app.mode, Mode::PluginForm(_)) && screen.contains("Add plugin") && screen.contains("Command"), "{screen}");
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::PluginForm(_)), "an empty command keeps the form open");
    assert!(app.shown_status().is_some_and(|(_, bad)| *bad));
    typed(&mut app, "some-command --flag");
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Confirm(Pending::Enable(_))), "sx starts the plugin and asks");
    assert!(app.cfg.plugins.is_empty(), "nothing is saved before the answer");
    let screen = render(&mut app);
    assert!(screen.contains("Plugin test.mock"), "{screen}");
    key(&mut app, KeyCode::Char('n'));
    assert!(app.cfg.plugins.is_empty(), "no saves nothing");
    ctrl(&mut app, 'n');
    typed(&mut app, "some-command --flag");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char('y'));
    let spec = &app.cfg.plugins["test.mock"];
    assert_eq!(spec.command, ["some-command", "--flag"]);
    assert!(spec.enabled && spec.approved_name == "test.mock");
    assert!(config::Config::load(&app.dir).unwrap().plugins.contains_key("test.mock"), "it is saved");
    ctrl(&mut app, 'n');
    typed(&mut app, "again");
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::PluginForm(_)));
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("exists")), "the name is taken");
}

#[test]
fn a_plugin_that_has_no_namespace_is_refused_when_added() {
    let (_t, mut app) = app();
    app.plug_mock = Some("ok".into());
    app.switch_tab(Tab::Plugins);
    ctrl(&mut app, 'n');
    typed(&mut app, "some-command");
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::PluginForm(_)));
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("namespace.name")), "{:?}", app.shown_status());
    assert!(app.cfg.plugins.is_empty());
}

#[test]
fn the_review_has_colors() {
    let text = "Plugin inv (inv 1.2)\nCommand: ssh box inv\n\nPermissions:\n  - read your host list\n\nEnvironments:\n  - inv/live  features: badge\n    Asks before these commands: rm -r*\n\nNot supported by this sx, ignored: teleport\n";
    let lines = super::plugins::review_lines(text);
    let color_of = |line: usize, word: &str| lines[line].spans.iter().find(|s| s.content.contains(word)).and_then(|s| s.style.fg.or(lines[line].style.fg));
    assert_eq!(color_of(3, "Permissions:"), Some(Color::Yellow), "the name of a block");
    assert_eq!(color_of(4, "-"), Some(Color::Green), "the bullet of a permission");
    assert_eq!(color_of(7, "inv/live"), Some(Color::Cyan), "the name of an item");
    assert_eq!(color_of(8, "rm -r*"), Some(Color::Red), "a command that it asks about");
    assert_eq!(color_of(10, "teleport"), Some(Color::Red));
    let plain: Vec<String> = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
    assert_eq!(
        plain.join(
            "
"
        ) + "
",
        text,
        "the colors change no character"
    );
}

#[test]
fn space_shows_the_review_and_y_turns_the_plugin_on() {
    let (_t, mut app) = with_plugins();
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(app.mode, Mode::Confirm(Pending::Enable(_))));
    let screen = render(&mut app);
    assert!(squash(&screen).contains("y allow n cancel ↑/↓ scroll F2 select text"), "{screen}");
    assert!(
        screen.contains("Allow plugin") && screen.contains("Plugin mock") && screen.contains("- mock/aliases") && !screen.contains("content hash"),
        "{screen}"
    );
    assert!(!app.cfg.plugins["mock"].enabled, "nothing is approved yet");
    key(&mut app, KeyCode::Down);
    assert!(matches!(app.mode, Mode::Confirm(Pending::Enable(_))), "scrolling keeps the question");
    key(&mut app, KeyCode::Char('y'));
    let spec = &app.cfg.plugins["mock"];
    assert!(spec.enabled && !spec.approved_hash.is_empty() && spec.caps.contains(&"snippets".to_string()));
    assert!(app.plug_asking.is_none());
    assert!(app.plug_cache.contains_key("mock"), "the approved content is kept");
    assert!(app.snippets.contains(&"mock/aliases".to_string()), "its snippets are listed");
    assert!(app.cfg.plugin_envs.contains_key("mock/prod") && app.cfg.plugin_profiles.contains_key("mock/ops"));
    let screen = render(&mut app);
    assert!(screen.contains("on ") && screen.contains("2 snippets, 1 profiles, 1 environments"), "{screen}");
    assert!(screen.contains("mock/ops") && screen.contains("mock/prod"), "the names of what it gives: {screen}");
    assert!(config::Config::load(&app.dir).unwrap().plugins["mock"].enabled, "it is saved");
}

#[test]
fn any_other_key_cancels_the_review_and_the_plugin_stays_off() {
    let (_t, mut app) = with_plugins();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Char('n'));
    assert!(matches!(app.mode, Mode::Normal) && app.plug_asking.is_none());
    assert!(!app.cfg.plugins["mock"].enabled && !app.plug_cache.contains_key("mock"));
    assert!(!render(&mut app).contains("Allow mock?"));
}

#[test]
fn a_mouse_press_on_the_review_only_blinks_it() {
    let (_t, mut app) = with_plugins();
    key(&mut app, KeyCode::Char(' '));
    click(&mut app, 5, 5);
    assert!(matches!(app.mode, Mode::Confirm(Pending::Enable(_))) && app.flash.is_some());
}

#[test]
fn space_on_a_plugin_that_is_on_turns_it_off_and_forgets_what_it_gave() {
    let (_t, mut app) = with_plugins();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Char('y'));
    assert!(app.snippets.contains(&"mock/aliases".to_string()));
    key(&mut app, KeyCode::Char(' '));
    let spec = &app.cfg.plugins["mock"];
    assert!(!spec.enabled && spec.caps.is_empty() && spec.approved_hash.is_empty());
    assert!(!app.snippets.contains(&"mock/aliases".to_string()));
    assert!(app.cfg.plugin_envs.is_empty() && app.plug_cache.is_empty());
}

#[test]
fn a_plugin_whose_content_changed_is_marked_and_space_asks_again() {
    let (_t, mut app) = with_plugins();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Char('y'));
    app.plug_cache.get_mut("mock").unwrap().changed = true;
    let screen = render(&mut app);
    assert!(screen.contains("changed") && screen.contains("other content than you approved"), "{screen}");
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(app.mode, Mode::Confirm(Pending::Enable(_))), "it asks again and does not turn it off");
    assert!(app.cfg.plugins["mock"].enabled);
}

#[test]
fn a_plugin_that_fails_the_review_stays_off_with_the_reason() {
    let (_t, mut app) = with_plugins();
    app.plug_mock = Some("crash".into());
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.starts_with("mock: ")), "{:?}", app.shown_status());
    assert!(!app.cfg.plugins["mock"].enabled);
}

#[test]
fn shift_up_and_down_change_the_order_the_plugins_run_in() {
    let (_t, mut app) = with_plugins();
    assert_eq!(app.plugin_names(), ["mock", "other"]);
    shift(&mut app, KeyCode::Down);
    assert_eq!(app.plugin_names(), ["other", "mock"]);
    assert_eq!(app.selected_plugin().as_deref(), Some("mock"), "the selection follows the plugin");
    assert_eq!(config::Config::load(&app.dir).unwrap().plugin_order, ["other", "mock"]);
    shift(&mut app, KeyCode::Down);
    assert_eq!(app.plugin_names(), ["other", "mock"], "the last one stays last");
    shift(&mut app, KeyCode::Up);
    assert_eq!(app.plugin_names(), ["mock", "other"]);
}

#[test]
fn ctrl_d_removes_a_plugin_after_a_question() {
    let (_t, mut app) = with_plugins();
    ctrl(&mut app, 'd');
    assert!(matches!(app.mode, Mode::Confirm(Pending::Plugin(_))));
    key(&mut app, KeyCode::Char('n'));
    assert!(app.cfg.plugins.contains_key("mock"));
    ctrl(&mut app, 'd');
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(app.plugin_names(), ["other"]);
    assert!(!config::Config::load(&app.dir).unwrap().plugins.contains_key("mock"));
}

#[test]
fn clicking_a_plugin_selects_it_and_a_double_click_asks_to_turn_it_on() {
    let (_t, mut app) = with_plugins();
    render(&mut app);
    let r = app.hits.plug_list;
    click(&mut app, r.x + 3, r.y + 1);
    assert_eq!(app.selected_plugin().as_deref(), Some("other"));
    click(&mut app, r.x + 3, r.y);
    assert_eq!(app.selected_plugin().as_deref(), Some("mock"));
    click(&mut app, r.x + 3, r.y);
    assert!(matches!(app.mode, Mode::Confirm(Pending::Enable(_))));
}

#[test]
fn the_detail_of_a_plugin_has_each_row_once_and_says_what_it_did_to_the_hosts() {
    let (_t, mut app) = with_plugins();
    app.cfg.plugins.get_mut("mock").unwrap().enabled = true;
    app.cfg.plugins.get_mut("mock").unwrap().caps = vec!["hosts".to_string(), "snippets".to_string()];
    app.plug_notes.insert("mock".to_string(), "1 snippets, 0 profiles, 0 environments".to_string());
    app.plug_hosts_note.insert("mock".to_string(), crate::plugin::hosts::Info { hosts: 1, received: 28, added: 1, removed: 28, dropped: 0 }.text());
    let screen = render(&mut app);
    let count = |word: &str| screen.lines().filter(|l| l.contains(&format!("│ {word} "))).count();
    assert_eq!((count("approved"), count("content"), count("hosts")), (1, 1, 1), "{screen}");
    assert!(squash(&screen).contains("got 28 hosts and gave back 1: 1 added, 28 removed"), "{screen}");
}

#[test]
fn what_the_background_refresh_found_shows_for_each_plugin() {
    let (_t, mut app) = with_plugins();
    let (tx, rx) = std::sync::mpsc::channel();
    app.plugin_rx = Some(rx);
    let found = crate::plugin::content::Found { count: 3, profiles: 1, envs: 0, bytes: 10, changed: false };
    let content = vec![("mock".to_string(), Ok(found)), ("other".to_string(), Err("down".to_string()))];
    tx.send(crate::plugin::hosts::Refreshed { content, ..Default::default() }).unwrap();
    app.poll_plugins();
    assert!(app.plugin_rx.is_none());
    assert!(render(&mut app).contains("3 snippets, 1 profiles, 0 environments"));
    app.plug_state.select(Some(1));
    assert!(render(&mut app).contains("fails: down"));
}

#[test]
fn the_plugins_tab_fits_the_tab_bar_and_a_click_on_it_opens_it() {
    let (_t, mut app) = app();
    let screen = render(&mut app);
    assert!(screen.contains("Plugins"), "{screen}");
    let r = app.hits.tabs[4];
    click(&mut app, r.x + 1, r.y);
    assert_eq!(app.tab, Tab::Plugins);
}

/// An app that has a profile and an environment from the plugin `inv`.
fn with_plugin_profile_and_env() -> (tempfile::TempDir, App) {
    let (t, mut app) = app();
    let content: crate::plugin::content::Content = serde_json::from_value(serde_json::json!({
        "profiles": [{"name": "ops", "snippets": ["aliases"], "prompt": "fino", "themes": [], "title": true}],
        "envs": [{"name": "live", "label": "LIVE", "color": "red", "patterns": ["web*"], "features": ["badge", "confirm"], "guard": ["rm -r*"]}],
    }))
    .unwrap();
    crate::plugin::content::store(&app.dir, "inv", content).unwrap();
    app.cfg.plugin_profiles = crate::plugin::content::profiles(&app.dir);
    app.cfg.plugin_envs = crate::plugin::content::envs(&app.dir);
    (t, app)
}

#[test]
fn an_item_from_a_plugin_has_the_plugin_mark_on_every_page() {
    let (_t, mut app) = app();
    let content: crate::plugin::content::Content = serde_json::from_value(serde_json::json!({
        "snippets": [{"name": "deploy", "content": "echo hi
    "}],
        "profiles": [{"name": "ops", "snippets": ["aliases"], "prompt": "fino", "themes": [], "title": true}],
        "envs": [{"name": "live", "label": "LIVE", "color": "red", "patterns": ["web*"], "features": ["badge"], "guard": []}],
    }))
    .unwrap();
    crate::plugin::content::store(&app.dir, "inv", content).unwrap();
    app.cfg.plugin_profiles = crate::plugin::content::profiles(&app.dir);
    app.cfg.plugin_envs = crate::plugin::content::envs(&app.dir);
    app.reload_snippets(None);
    for (tab, own, plugin) in [(Tab::Snippets, "aliases", "inv/deploy"), (Tab::Profiles, "default", "inv/ops"), (Tab::Envs, "prod", "inv/live")] {
        app.switch_tab(tab);
        let screen = render(&mut app);
        assert!(screen.contains(&format!("⊕ {plugin}")), "{tab:?}: {screen}");
        assert!(!screen.contains(&format!("⊕ {own}")) && !screen.contains(&format!("⊕ {plugin}x")), "{tab:?}: an item of the user has no mark");
    }
}

#[test]
fn a_profile_from_a_plugin_is_listed_read_only_and_cannot_be_changed() {
    let (_t, mut app) = with_plugin_profile_and_env();
    app.switch_tab(Tab::Profiles);
    let own = app.cfg.profiles.len();
    assert_eq!(app.profile_names().len(), own + 1);
    app.prof_state.select(Some(own));
    let screen = render(&mut app);
    assert!(screen.contains("inv/ops") && screen.contains("read-only, ^Y copies"), "{screen}");
    let before = app.cfg.clone();
    ctrl(&mut app, 'd');
    assert!(matches!(app.mode, Mode::Normal), "no question to delete it");
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("read-only") && m.contains("inv")));
    app.prof_focus = ProfFocus::Snippets;
    key(&mut app, KeyCode::Char(' '));
    app.prof_focus = ProfFocus::Prompt;
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char(' '));
    app.toggle_terminal(false);
    assert_eq!(app.cfg.profiles, before.profiles, "nothing of the user changed");
    assert_eq!(app.cfg.plugin_profiles, before.plugin_profiles);
    assert!(app.cfg.profile("inv/ops").is_some_and(|p| p.prompt.as_deref() == Some("fino")), "and it still reads right");
}

#[test]
fn a_profile_from_a_plugin_can_be_copied_and_the_copy_is_the_users_own() {
    let (_t, mut app) = with_plugin_profile_and_env();
    app.switch_tab(Tab::Profiles);
    let own = app.cfg.profiles.len();
    app.prof_state.select(Some(own));
    ctrl(&mut app, 'y');
    assert!(matches!(&app.mode, Mode::Input(InputKind::DuplicateProfile(from), name) if from == "inv/ops" && name == "ops-copy"), "{:?}", app.mode);
    key(&mut app, KeyCode::Enter);
    let copy = &app.cfg.profiles["ops-copy"];
    assert_eq!((copy.prompt.as_deref(), copy.snippets.as_slice()), (Some("fino"), ["inv/aliases".to_string()].as_slice()));
    assert_eq!(app.selected_profile().as_deref(), Some("ops-copy"));
    app.toggle_terminal(false);
    assert!(!app.cfg.profiles["ops-copy"].title, "the copy can be changed");
    assert!(app.cfg.plugin_profiles["inv/ops"].title, "the original cannot");
}

#[test]
fn an_environment_from_a_plugin_is_listed_read_only_and_cannot_be_changed() {
    let (_t, mut app) = with_plugin_profile_and_env();
    app.switch_tab(Tab::Envs);
    let own = app.cfg.envs.len();
    assert_eq!(app.env_names().len(), own + 1);
    app.env_state.select(Some(own));
    let screen = render(&mut app);
    assert!(screen.contains("inv/live") && screen.contains("LIVE") && screen.contains("read-only, ^Y copies") && screen.contains("rm -r*"), "{screen}");
    let before = app.cfg.clone();
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.env_focus, envs::EnvFocus::List, "the fields are not opened");
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("read-only")));
    for c in ['d', 'r'] {
        ctrl(&mut app, c);
        assert!(matches!(app.mode, Mode::Normal), "ctrl-{c} opens nothing");
    }
    assert_eq!(app.cfg.envs, before.envs);
    assert_eq!(app.cfg.plugin_envs, before.plugin_envs);
}

#[test]
fn an_environment_from_a_plugin_can_be_copied_and_the_copy_is_the_users_own() {
    let (_t, mut app) = with_plugin_profile_and_env();
    app.switch_tab(Tab::Envs);
    let own = app.cfg.envs.len();
    app.env_state.select(Some(own));
    ctrl(&mut app, 'y');
    assert!(matches!(&app.mode, Mode::Input(InputKind::DuplicateEnv(from), name) if from == "inv/live" && name == "live-copy"), "{:?}", app.mode);
    key(&mut app, KeyCode::Enter);
    let copy = &app.cfg.envs["live-copy"];
    assert_eq!((copy.label.as_str(), copy.guard.as_slice()), ("LIVE", ["rm -r*".to_string()].as_slice()));
    assert_eq!(app.selected_env().as_deref(), Some("live-copy"));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.env_focus, envs::EnvFocus::Fields, "the copy can be edited");
}

#[test]
fn a_plugin_at_a_url_is_added_off_and_shown_with_its_url() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Plugins);
    crate::plugin::cmd::add_url(&mut app.cfg, "remote", "wss://plugins.example.com/sx").unwrap();
    let spec = &app.cfg.plugins["remote"];
    assert_eq!(spec.url.as_deref(), Some("wss://plugins.example.com/sx"));
    assert!(spec.command.is_empty() && !spec.enabled);
    let screen = render(&mut app);
    assert!(screen.contains("remote") && screen.contains("wss://plugins.example.com/sx") && screen.contains("url"), "{screen}");
    ctrl(&mut app, 'n');
    key(&mut app, KeyCode::Right); // Tab to the first field first: the choice is the first row
    key(&mut app, KeyCode::BackTab);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "ws://plugins.example.com");
    key(&mut app, KeyCode::Enter);
    assert!(app.shown_status().is_some_and(|(m, bad)| *bad && m.contains("this machine")), "a ws URL to another machine is refused");
    assert!(matches!(app.mode, Mode::PluginForm(_)) && app.cfg.plugins.len() == 1);
}

#[test]
fn the_add_plugin_form_puts_the_cursor_after_the_text_and_shows_the_token_for_a_url_only() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Plugins);
    ctrl(&mut app, 'n');
    typed(&mut app, "abc");
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let cursor = term.get_cursor_position().unwrap();
    let buf = term.backend().buffer().clone();
    let row: String = (0..buf.area.width).map(|x| buf[(x, cursor.y)].symbol().to_string()).collect();
    let text_at = row.find("abc").map(|b| row[..b].chars().count()).unwrap() as u16;
    assert_eq!(cursor.x, text_at + 3, "the cursor is right after the text: {row}");
    let screen = render(&mut app);
    assert!(!screen.contains("Token") && !screen.contains("starts the plugin"), "{screen}");
    key(&mut app, KeyCode::BackTab);
    key(&mut app, KeyCode::Right);
    let screen = render(&mut app);
    assert!(screen.contains("Token"), "{screen}");
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    typed(&mut app, "hunter2");
    let screen = render(&mut app);
    assert!(!screen.contains("hunter2") && screen.contains("•••••••"), "the token is hidden: {screen}");
}

#[test]
fn a_click_on_the_transport_row_changes_it_only_on_a_choice() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Plugins);
    ctrl(&mut app, 'n');
    render(&mut app);
    let r = app.hits.plug_form_fields;
    let text_x = r.x + 17;
    click(&mut app, text_x + 12, r.y);
    assert!(matches!(&app.mode, Mode::PluginForm(f) if f.is_websocket()));
    click(&mut app, r.x + 3, r.y);
    assert!(matches!(&app.mode, Mode::PluginForm(f) if f.is_websocket()), "the label keeps the choice");
    click(&mut app, text_x + 2, r.y);
    assert!(matches!(&app.mode, Mode::PluginForm(f) if !f.is_websocket()));
}

#[test]
fn ctrl_c_closes_a_popup_and_does_not_quit() {
    let (_t, mut app) = app();
    app.switch_tab(Tab::Plugins);
    ctrl(&mut app, 'n');
    ctrl(&mut app, 'c');
    assert!(matches!(app.mode, Mode::Normal) && !app.quit, "the form closes");
    app.switch_tab(Tab::Snippets);
    ctrl(&mut app, 'n');
    assert!(matches!(app.mode, Mode::Input(..)));
    ctrl(&mut app, 'c');
    assert!(matches!(app.mode, Mode::Normal) && !app.quit, "the prompt closes");
    ctrl(&mut app, 'c');
    assert!(app.quit, "with nothing open, Ctrl-C quits");
}

/// An app with the hosts of `app()` and a host that only the history knows, selected by name.
fn app_with_a_history_host() -> (tempfile::TempDir, App) {
    let (t, mut app) = app();
    let mut hosts = app.hosts.clone();
    hosts.push(HostEntry::new("typo-host", Source::History));
    app.cfg.hosts.entry("typo-host".into()).or_default().favorite = true;
    app.cfg.hosts.entry("alpha".into()).or_default().favorite = true;
    app.cfg.save(&app.dir).unwrap();
    crate::history::append(&app.dir, &crate::history::Entry { when: 1, host: "typo-host".into(), secs: 1, outcome: "failed".into() }).unwrap();
    app.set_hosts(hosts);
    typed(&mut app, "typo-host");
    assert_eq!(app.history_host().as_deref(), Some("typo-host"), "an exact name selects the host");
    (t, app)
}

#[test]
fn ctrl_d_deletes_a_history_host_after_a_question() {
    let (t, mut app) = app_with_a_history_host();
    ctrl(&mut app, 'd');
    assert!(matches!(app.mode, Mode::Confirm(Pending::Host(_))));
    assert!(squash(&render(&mut app)).contains("Delete host typo-host from the history"));
    key(&mut app, KeyCode::Char('n'));
    assert!(app.hosts.iter().any(|h| h.alias == "typo-host"), "any other key keeps it");
    ctrl(&mut app, 'd');
    key(&mut app, KeyCode::Char('y'));
    assert!(!app.hosts.iter().any(|h| h.alias == "typo-host"));
    assert!(app.hosts.iter().any(|h| h.alias == "alpha"));
    let saved = config::Config::load(t.path()).unwrap();
    assert!(!saved.hosts.contains_key("typo-host"), "the config forgets it");
    assert!(saved.hosts["alpha"].favorite, "the other hosts keep their options");
    assert_eq!(crate::history::count_for_host(t.path(), "typo-host"), 0, "its sessions go too");
}

#[test]
fn ctrl_d_leaves_a_host_from_the_ssh_files_alone() {
    let (_t, mut app) = app();
    typed(&mut app, "alpha");
    assert_eq!(app.selected_host().map(|i| app.hosts[i].alias.as_str()), Some("alpha"));
    ctrl(&mut app, 'd');
    assert!(matches!(app.mode, Mode::Normal), "no question for a host that sx cannot delete");
    assert!(squash(&render(&mut app)).contains("only a host from the history can be deleted"));
    assert!(app.hosts.iter().any(|h| h.alias == "alpha"));
}

#[test]
fn the_delete_hint_shows_only_for_a_history_host() {
    let (_t, mut app) = app_with_a_history_host();
    let screen = squash(&render(&mut app));
    assert!(screen.contains("^D del") && !screen.contains("Tab next"), "{screen}");
    assert!(bold_at(&mut app, "^D"));
    app.set_filter("alpha");
    let screen = squash(&render(&mut app));
    assert!(screen.contains("Tab next") && !screen.contains("^D del"), "a host from the ssh files cannot be deleted");
}
