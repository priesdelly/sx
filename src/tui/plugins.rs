//! Plugins tab: the plugins in the order they run, turning them on and off, and refreshing them.

use super::*;
use ratatui::widgets::Wrap;
use crate::plugin::{cmd, content, hosts as plugin_hosts, spec::PluginSpec};

/// What the user is asked to allow, and how far the text is scrolled.
pub(super) struct Asking {
    pub review: cmd::Review,
    pub scroll: u16,
    /// A plugin that is not saved yet. It is saved when the user says yes.
    pub new: Option<PluginSpec>,
}

/// The state of a plugin for its row.
fn state_of(spec: &PluginSpec, cache: &content::Cache, name: &str) -> (&'static str, Color) {
    if !spec.enabled {
        ("off", Color::DarkGray)
    } else if cache.get(name).is_some_and(|e| e.changed) {
        ("changed", Color::Yellow)
    } else {
        ("on", Color::Green)
    }
}

/// The capabilities of a plugin, short, for the row.
fn caps_text(spec: &PluginSpec) -> String {
    spec.caps.iter().map(|c| c.strip_prefix("hook.").unwrap_or(c)).collect::<Vec<_>>().join(" ")
}

impl App {
    /// The names of the plugins, in the order that they run.
    pub(super) fn plugin_names(&self) -> Vec<String> {
        crate::plugin::ordered(&self.cfg).into_iter().map(|(n, _)| n.to_string()).collect()
    }

    pub(super) fn selected_plugin(&self) -> Option<String> {
        self.plugin_names().get(self.plug_state.selected()?).cloned()
    }

    /// Reads the approved content again after a plugin was turned on, off or removed, and the lists
    /// that show it.
    pub(super) fn reload_plugin_content(&mut self) {
        self.plug_cache = content::load(&self.dir);
        self.cfg.plugin_profiles = content::profiles(&self.dir);
        self.cfg.plugin_envs = content::envs(&self.dir);
        self.cfg.enforce(&self.hosts);
        self.snippets = config::list_snippets(&self.dir);
        self.payload_cache = None;
    }

    /// Starts a refresh of the hosts and of the content in the background.
    /// Asks the plugins. With `fresh`, they are told to skip their caches.
    pub(super) fn refresh_plugins(&mut self, fresh: bool) {
        if self.plugin_rx.is_some() {
            return self.say("the plugins are being asked already");
        }
        if !self.cfg.plugins.values().any(|p| p.enabled) {
            return self.say("no plugin is on");
        }
        #[cfg(test)]
        if self.plug_mock.is_some() {
            return;
        }
        let (cfg, dir, home) = (self.cfg.clone(), self.dir.clone(), self.home.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(plugin_hosts::refresh(home.as_deref(), &cfg, &dir, fresh).1);
        });
        self.plugin_rx = Some(rx);
        self.say("asking the plugins ...");
    }

    /// Saves the plugins, reads their content again and asks the plugins that are on for the hosts.
    fn save_plugins(&mut self) {
        self.save_cfg();
        self.reload_plugin_content();
        if self.cfg.plugins.values().any(|p| p.enabled) {
            if self.plugin_rx.is_none() {
                self.refresh_plugins(false);
            }
        } else {
            let hosts = plugin_hosts::base_hosts(self.home.as_deref(), &self.cfg);
            self.set_hosts(hosts);
        }
    }

    /// Starts a plugin that is not saved, and asks the user to allow it. It is saved under the name
    /// that the plugin gives, when the user says yes.
    pub(super) fn start_add(&mut self, spec: PluginSpec) -> Result<(), String> {
        let mut transport = self.review_transport("new", &spec);
        let review = match cmd::review_new(&spec, transport.as_mut()) {
            Ok(r) => r,
            Err(e) => {
                let first = transport.stderr().lines().map(str::trim).find(|l| !l.is_empty()).map(|l| format!(" (stderr: {l})")).unwrap_or_default();
                return Err(format!("{e}{first}"));
            }
        };
        if self.cfg.plugins.contains_key(&review.name) {
            return Err(format!("a plugin named {} exists, remove it first", review.name));
        }
        if review.grant.is_empty() {
            return Err(format!("{} offers nothing that this sx can use", review.name));
        }
        let name = review.name.clone();
        self.plug_asking = Some(Asking { review, scroll: 0, new: Some(spec) });
        self.mode = Mode::Confirm(Pending::Enable(name));
        Ok(())
    }

    pub(super) fn remove_plugin(&mut self, name: &str) {
        match cmd::remove(&mut self.cfg, name) {
            Ok(()) => {
                content::forget(&self.dir, name);
                self.plug_notes.remove(name);
                self.save_plugins();
                self.plug_state.select(Some(0));
                self.say(format!("removed {name}"));
            }
            Err(e) => self.fail(e),
        }
    }

    fn disable_plugin(&mut self, name: &str) {
        match cmd::disable(&mut self.cfg, name) {
            Ok(()) => {
                content::forget(&self.dir, name);
                self.plug_notes.remove(name);
                self.save_plugins();
                self.say(format!("{name} is off"));
            }
            Err(e) => self.fail(e),
        }
    }

    /// The transport for the review of a plugin: it never keeps the process, and it takes any name.
    fn review_transport(&self, name: &str, spec: &PluginSpec) -> Box<dyn crate::plugin::transport::Transport> {
        #[cfg(test)]
        if let Some(mode) = &self.plug_mock {
            return Box::new(crate::plugin::tests::mock(mode));
        }
        crate::plugin::review_transport(name, spec, &self.dir)
    }

    /// Starts the plugin once and asks what it may do. The plugin is on after the user says yes.
    fn start_enable(&mut self, name: &str) {
        let Some(spec) = self.cfg.plugins.get(name).cloned() else { return };
        let mut transport = self.review_transport(name, &spec);
        match cmd::review(&self.cfg, name, transport.as_mut()) {
            Ok(r) if r.grant.is_empty() => self.fail(format!("{name} offers nothing that this sx can use")),
            Ok(review) => {
                self.plug_asking = Some(Asking { review, scroll: 0, new: None });
                self.mode = Mode::Confirm(Pending::Enable(name.to_string()));
            }
            Err(e) => {
                let first = transport.stderr().lines().map(str::trim).find(|l| !l.is_empty()).map(|l| format!(" (stderr: {l})")).unwrap_or_default();
                self.fail(format!("{name}: {e}{first}"));
            }
        }
    }

    /// The user said yes to the review.
    pub(super) fn approve_plugin(&mut self, name: &str) {
        let Some(asking) = self.plug_asking.take() else {
            return;
        };
        let r = asking.review.clone();
        if r.name != name {
            return;
        }
        let saved = match &asking.new {
            Some(spec) => cmd::install(&mut self.cfg, spec, &r),
            None => cmd::approve(&mut self.cfg, &r).map_err(|e| e.to_string()),
        };
        let stored = saved.and_then(|()| content::store(&self.dir, name, r.content.clone()).map_err(|e| format!("cannot save the content: {e}")));
        match stored {
            Ok(()) => {
                self.plug_notes.remove(name);
                self.save_plugins();
                self.say(format!("{name} is on"));
                self.refresh_plugins(false);
            }
            Err(e) => self.fail(e),
        }
    }

    /// Space: turn a plugin off, or ask to turn it on. A plugin whose content changed is asked again.
    fn toggle_plugin(&mut self) {
        let Some(name) = self.selected_plugin() else { return };
        let changed = self.plug_cache.get(&name).is_some_and(|e| e.changed);
        match self.cfg.plugins.get(&name) {
            Some(spec) if spec.enabled && !changed => self.disable_plugin(&name),
            Some(_) => self.start_enable(&name),
            None => {}
        }
    }

    fn move_plugin(&mut self, to: cmd::Place) {
        let Some(name) = self.selected_plugin() else { return };
        if cmd::move_plugin(&mut self.cfg, &name, to).is_ok() {
            self.save_plugins();
            let at = self.plugin_names().iter().position(|n| *n == name).unwrap_or(0);
            self.plug_state.select(Some(at));
        }
    }

    pub(super) fn on_key_plugins(&mut self, k: KeyEvent) {
        if self.global_nav(k) {
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let len = self.plugin_names().len();
        match k.code {
            KeyCode::Up if shift => self.move_plugin(cmd::Place::Up),
            KeyCode::Down if shift => self.move_plugin(cmd::Place::Down),
            KeyCode::Up => Self::move_sel(&mut self.plug_state, len, -1),
            KeyCode::Down => Self::move_sel(&mut self.plug_state, len, 1),
            KeyCode::Char(' ') | KeyCode::Enter => self.toggle_plugin(),
            KeyCode::Char('n') if ctrl => self.mode = Mode::PluginForm(Box::new(PluginForm::new())),
            KeyCode::Char('d') if ctrl => {
                if let Some(n) = self.selected_plugin() {
                    self.mode = Mode::Confirm(Pending::Plugin(n));
                }
            }
            KeyCode::Char('r') if ctrl => self.refresh_plugins(true),
            KeyCode::Esc => self.quit = true,
            _ => {}
        }
    }

    pub(super) fn mouse_plugins(&mut self, x: u16, y: u16, wheel: Option<isize>, click: bool) {
        let len = self.plugin_names().len();
        if let Some(d) = wheel {
            return Self::move_sel(&mut self.plug_state, len, d);
        }
        let list = self.hits.plug_list;
        if click && inside(list, x, y) {
            let i = self.plug_state.offset() + (y - list.y) as usize;
            if i < len {
                self.plug_state.select(Some(i));
                if self.is_double_click(Tab::Plugins, i) {
                    self.toggle_plugin();
                }
            }
        }
    }

    /// The scroll keys of the review. True when the key was one of them.
    pub(super) fn scroll_review(&mut self, k: KeyEvent) -> bool {
        let Some(a) = self.plug_asking.as_mut() else { return false };
        match k.code {
            KeyCode::Up => a.scroll = a.scroll.saturating_sub(1),
            KeyCode::Down => a.scroll = a.scroll.saturating_add(1),
            KeyCode::PageUp => a.scroll = a.scroll.saturating_sub(10),
            KeyCode::PageDown => a.scroll = a.scroll.saturating_add(10),
            _ => return false,
        }
        true
    }

    pub(super) fn draw_plugins(&mut self, f: &mut Frame, area: Rect) {
        let dim = Style::new().add_modifier(Modifier::DIM);
        if let Some(a) = &self.plug_asking {
            let lines = cmd::show(&a.review).lines().count() as u16;
            let scroll = a.scroll.min(lines.saturating_sub(area.height.saturating_sub(2)));
            let mut text = review_lines(&cmd::show(&a.review));
            text.push(Line::raw(""));
            text.push(Line::styled("↑/↓ scrolls", dim));
            let block = Block::bordered().title(" Allow plugin ").border_style(Style::new().fg(Color::Yellow));
            f.render_widget(Paragraph::new(text).block(block).scroll((scroll, 0)), area);
            self.hits.plug_list = Rect::default();
            return;
        }
        let detail_h = if area.height >= 16 { 11 } else { 0 };
        let [list_a, detail_a] = Layout::vertical([Constraint::Min(3), Constraint::Length(detail_h)]).areas(area);
        let block = Block::bordered().title(" Plugins, in the order they run ");
        let inner = block.inner(list_a);
        let [head_a, rows_a] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
        self.hits.plug_list = rows_a;
        let names = self.plugin_names();
        let rows: Vec<ListItem> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let spec = &self.cfg.plugins[name];
                let (state, color) = state_of(spec, &self.plug_cache, name);
                ListItem::new(Line::from(vec![
                    Span::styled(format!(" {:<3}", i + 1), dim),
                    Span::raw(format!("{name:<16} ")),
                    Span::styled(format!("{state:<8}"), Style::new().fg(color)),
                    Span::styled(format!("{:<10}", transport_of(spec)), dim),
                    Span::styled(format!("{:<30}", truncate(&caps_text(spec), 29)), Style::new().fg(Color::Cyan)),
                    Span::styled(cmd::target(spec), dim),
                ]))
            })
            .collect();
        if names.is_empty() {
            let hint = vec![
                Line::raw(""),
                Line::raw(" No plugins yet. Press Ctrl-N, then type a name and a command."),
                Line::styled(" A plugin is off until you turn it on and say what it may do.", dim),
            ];
            f.render_widget(Paragraph::new(hint).block(block), list_a);
        } else {
            f.render_widget(block, list_a);
            let head = format!(" {:<3}{:<17}{:<8}{:<10}{:<30}{}", "#", "name", "state", "transport", "offers", "command or url");
            f.render_widget(Paragraph::new(head).style(Style::new().add_modifier(Modifier::BOLD)), head_a);
            let list = List::new(rows).highlight_style(Style::new().add_modifier(Modifier::REVERSED));
            f.render_stateful_widget(list, rows_a, &mut self.plug_state);
            Self::scrollbar(f, Rect { x: list_a.x, width: list_a.width, ..rows_a }, names.len(), self.plug_state.offset());
        }
        if detail_h == 0 {
            return;
        }
        let Some(name) = self.selected_plugin() else {
            f.render_widget(Block::bordered().title(" Plugin "), detail_a);
            return;
        };
        let spec = &self.cfg.plugins[&name];
        let key = |t: &str| Span::styled(format!(" {t:<13}"), dim);
        let mut lines = vec![Line::from(vec![key(cmd::target_label(spec)), Span::raw(cmd::target(spec))])];
        let approved = if spec.enabled { spec.caps.join(", ") } else { "nothing: it is off".to_string() };
        lines.push(Line::from(vec![key("approved"), Span::raw(approved)]));
        // What the plugin gave at the last refresh. Before a refresh it is the approved content.
        let content = self.plug_notes.get(&name).cloned().or_else(|| {
            self.plug_cache.get(&name).map(|e| {
                let c = &e.content;
                format!("{} snippets, {} profiles, {} environments (approved)", c.snippets.len(), c.profiles.len(), c.envs.len())
            })
        });
        if let Some(text) = content {
            lines.push(Line::from(vec![key("content"), Span::raw(text)]));
        }
        if let Some(e) = self.plug_cache.get(&name) {
            let names = |list: Vec<String>| match list.len() {
                0 => String::new(),
                n if n > 6 => format!("{} and {} more", list[..6].join(", "), n - 6),
                _ => list.join(", "),
            };
            let profiles = names(e.content.profiles.iter().map(|p| format!("{name}/{}", p.name)).collect());
            let envs = names(e.content.envs.iter().map(|v| format!("{name}/{}", v.name)).collect());
            for (what, list) in [("profiles", profiles), ("environments", envs)] {
                if !list.is_empty() {
                    lines.push(Line::from(vec![key(what), Span::raw(list)]));
                }
            }
        }
        if let Some(note) = self.plug_hosts_note.get(&name) {
            lines.push(Line::from(vec![key("hosts"), Span::raw(note.clone())]));
        }
        if self.plug_cache.get(&name).is_some_and(|e| e.changed) {
            lines.push(Line::styled(" It gives other content than you approved. The approved content stays in use. Press Space to review the new one.", Style::new().fg(Color::Yellow)));
        }
        if self.plug_stopped_by.as_deref() == Some(name.as_str()) {
            lines.push(Line::styled(format!(" {name} ended the host chain at the last refresh."), dim));
        }
        f.render_widget(Paragraph::new(lines).block(Block::bordered().title(format!(" {name} "))).wrap(Wrap { trim: false }), detail_a);
    }
}

/// How sx talks to the plugin: a command is stdio, and a URL is a WebSocket.
fn transport_of(spec: &PluginSpec) -> &'static str {
    if spec.url.is_some() { "websocket" } else { "stdio" }
}

/// Colors the text of a review. The text has a fixed shape: a line that starts at the left edge
/// names a block, a line with a bullet is a permission, and an indented line is an item.
pub(super) fn review_lines(text: &str) -> Vec<Line<'static>> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let block = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            if i == 0 {
                return Line::styled(line.to_string(), Style::new().add_modifier(Modifier::BOLD));
            }
            if let Some(rest) = line.strip_prefix("  - ") {
                // A permission is one text. An item has its name, two spaces, and what it has.
                let mut spans = vec![Span::raw("  "), Span::styled("- ", Style::new().fg(Color::Green))];
                match rest.split_once("  ") {
                    Some((name, more)) => {
                        spans.extend([Span::styled(name.to_string(), Style::new().fg(Color::Cyan)), Span::styled(format!("  {more}"), dim)])
                    }
                    None => spans.push(Span::raw(rest.to_string())),
                }
                return Line::from(spans);
            }
            if let Some(rest) = line.strip_prefix("    Asks before these commands: ") {
                return Line::from(vec![
                    Span::styled("    Asks before these commands: ", Style::new().fg(Color::Yellow)),
                    Span::styled(rest.to_string(), Style::new().fg(Color::Red)),
                ]);
            }
            if line.starts_with("  ") {
                return Line::raw(line.to_string());
            }
            if line.starts_with("Not supported") {
                return Line::styled(line.to_string(), Style::new().fg(Color::Red));
            }
            if line.starts_with("It offers nothing") {
                return Line::styled(line.to_string(), Style::new().fg(Color::Yellow));
            }
            if line.ends_with(':') || line.ends_with(" bytes):") {
                return Line::styled(line.to_string(), block);
            }
            match line.split_once(": ") {
                Some((label, rest)) => Line::from(vec![Span::styled(format!("{label}: "), dim), Span::raw(rest.to_string())]),
                None => Line::raw(line.to_string()),
            }
        })
        .collect()
}
