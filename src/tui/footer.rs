//! The two-line footer: status or input prompt, and the key hints.

use super::*;

impl App {
    pub(super) fn draw_footer(&self, f: &mut Frame, area: Rect) {
        let [top, bottom] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
        let blink = self.flash.is_some_and(|t| t.elapsed() < Duration::from_millis(200));
        let ask = |text: String| {
            let style = Style::new().fg(Color::Yellow);
            Line::styled(text, if blink { style.add_modifier(Modifier::REVERSED) } else { style })
        };
        let first = match &self.mode {
            Mode::Input(kind, buf) => {
                let label = match kind {
                    InputKind::NewSnippet => "new snippet name (.vim .tmux .inputrc .prompt = other kinds)".to_string(),
                    InputKind::NewProfile => "new profile name".to_string(),
                    InputKind::DuplicateSnippet(from) => format!("copy of snippet {from} as"),
                    InputKind::DuplicateProfile(from) => format!("copy of profile {from} as"),
                    InputKind::NewEnv => format!(
                        "new environment name ({} start from a template)",
                        config::env_templates().iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" ")
                    ),
                    InputKind::DuplicateEnv(from) => format!("copy of environment {from} as"),
                    InputKind::RenameEnv(from) => format!("rename environment {from} to"),
                };
                Line::from(vec![
                    Span::styled(format!(" {label}: "), Style::new().fg(Color::Cyan)),
                    Span::raw(buf.clone()),
                    Span::styled("▏", Style::new().fg(Color::Cyan)),
                ])
            }
            Mode::Confirm(Pending::Connect(args)) => {
                let host = crate::host_arg(args);
                let label = self.cfg.confirm_label(&host).unwrap_or_default();
                ask(format!(" Connect to {host} ({label})? (y/N)"))
            }
            Mode::Confirm(Pending::Unsaved(_)) => {
                let name = self.editor_name.as_deref().map(config::snippet_file).unwrap_or_default();
                ask(format!(" {name} has unsaved changes. Save? (y/n)"))
            }
            Mode::Confirm(Pending::Enable(name)) => ask(format!(" Allow {name} to do what the review says? (y/N)")),
            Mode::Confirm(p) => {
                let what = match p {
                    Pending::Snippet(n) => format!("snippet {n}"),
                    Pending::Profile(n) => format!("profile {n}"),
                    Pending::Env(n) => format!("environment {n}"),
                    Pending::Plugin(n) => format!("plugin {n}"),
                    Pending::Host(n) => format!("host {n} from the history, with its saved options"),
                    Pending::Connect(_) | Pending::Unsaved(_) | Pending::Enable(_) => String::new(),
                };
                ask(format!(" Delete {what}? (y/N)"))
            }
            Mode::HostSnippets(host) => Line::styled(format!(" Extra snippets for {host}, on top of its profile"), Style::new().fg(Color::Cyan)),
            Mode::HostForm(_) | Mode::OptionsPicker(_) | Mode::PluginForm(_) => match self.shown_status() {
                Some((m, true)) => Line::styled(format!(" {m}"), Style::new().fg(Color::Red)),
                _ => Line::raw(""),
            },
            _ => match self.shown_status() {
                Some((m, true)) => Line::styled(format!(" {m}"), Style::new().fg(Color::Red)),
                Some((m, false)) => Line::styled(format!(" {m}"), Style::new().fg(Color::Green)),
                None => Line::raw(""),
            },
        };
        f.render_widget(Paragraph::new(first), top);

        // (key, what it does): keys are highlighted, descriptions dimmed.
        let hints: &[(&str, &str)] = match (&self.mode, self.tab) {
            (Mode::Confirm(Pending::Enable(_)), _) => &[("y", "allow"), ("n", "cancel"), ("↑/↓", "scroll")],
            (Mode::Input(..), _) => &[("Enter", "create"), ("Esc", "cancel")],
            (Mode::HostSnippets(_), _) => &[("↑/↓", "choose"), ("Space", "toggle"), ("Esc", "close")],
            (Mode::HostForm(form), _) if form.is_naming() => &[("Enter", "add"), ("Esc", "cancel")],
            (Mode::HostForm(_), _) => &[
                ("Tab", "next field"),
                ("^←/→", "options"),
                ("^N", "new options"),
                ("^D", "delete options"),
                ("^S", "save"),
                ("Enter", "connect once"),
                ("Esc", "cancel"),
            ],
            (Mode::PluginForm(_), _) => &[("Enter", "add"), ("Esc", "cancel"), ("Tab", "next field")],
            (Mode::OptionsPicker(_), _) => &[("↑/↓", "choose"), ("Enter", "connect"), ("Esc", "close")],
            (_, Tab::Hosts) => &[
                ("Enter", "connect"),
                ("^P", "profile"),
                ("^T", "env"),
                ("^E", "extras"),
                ("^O", "opts"),
                ("^L", "pick"),
                ("^F", "fav"),
                ("^S/R", "sort"),
                ("Tab", "next"),
                ("Esc", "quit"),
            ],
            (_, Tab::Envs) if self.env_focus == envs::EnvFocus::Fields => &[("↑/↓", "field"), ("type", "edit"), ("Space", "toggle"), ("Esc", "done")],
            (_, Tab::Envs) => &[
                ("↑/↓", "choose"),
                ("Enter", "edit"),
                ("^N", "new"),
                ("^Y", "copy"),
                ("^R", "rename"),
                ("^D", "delete"),
                ("Tab", "next"),
                ("Esc", "quit"),
            ],
            (_, Tab::Plugins) => &[
                ("↑/↓", "choose"),
                ("Space", "on/off"),
                ("Shift-↑/↓", "order"),
                ("^N", "add"),
                ("^D", "remove"),
                ("^R", "refresh"),
                ("Tab", "next"),
                ("Esc", "quit"),
            ],
            (_, Tab::Settings) => &[("↑/↓", "choose"), ("Space", "change"), ("←/→", "step"), ("Tab", "next"), ("Esc", "quit")],
            (_, Tab::Snippets) if self.editor_focus => &[("Ctrl-S", "save"), ("Esc", "done")],
            (_, Tab::Snippets) => {
                &[("↑/↓", "choose"), ("Enter", "edit"), ("^N", "new"), ("^Y", "copy"), ("^D", "delete"), ("Tab", "next"), ("Esc", "quit")]
            }
            (_, Tab::Profiles) if self.prof_focus == ProfFocus::Prompt => {
                &[("↑/↓", "preview"), ("Enter", "use"), ("Space", "in sx-theme"), ("^E", "edit theme"), ("→", "snippets"), ("←/Esc", "back")]
            }
            (_, Tab::Profiles) if self.prof_focus == ProfFocus::Snippets => &[("Arrows", "choose"), ("Space", "toggle"), ("←/Esc", "back")],
            (_, Tab::Profiles) => {
                &[("↑/↓", "choose"), ("→", "prompt"), ("^N", "new"), ("^Y", "copy"), ("^D", "delete"), ("^G", "default"), ("Tab", "next"), ("Esc", "quit")]
            }
        };
        let key_style = Style::new().add_modifier(Modifier::BOLD);
        let desc_style = Style::new().add_modifier(Modifier::DIM);
        let toggle = ("F2", if self.mouse { "select text" } else { "mouse" });
        let mut hints = hints.to_vec();
        // On the Hosts page `Esc` clears a search first, and quits only when the box is empty.
        if matches!(self.mode, Mode::Normal) && self.tab == Tab::Hosts && !self.filter_text().is_empty() {
            for hint in hints.iter_mut().filter(|h| h.0 == "Esc") {
                hint.1 = "clear";
            }
        }
        // A host that only the history knows can be deleted. The hint takes the place of `Tab`, which
        // would not fit beside it in 110 columns.
        if matches!(self.mode, Mode::Normal) && self.tab == Tab::Hosts && self.history_host().is_some() {
            for hint in hints.iter_mut().filter(|h| h.0 == "Tab") {
                *hint = ("^D", "del");
            }
        }
        if !matches!(self.mode, Mode::Input(..) | Mode::HostSnippets(_) | Mode::HostForm(_) | Mode::OptionsPicker(_) | Mode::PluginForm(_)) {
            hints.push(toggle);
        }
        // A key that needs a host is not lit up while none is selected, and the pick key also
        // needs a host with named options. Enter still connects to typed text.
        let on_hosts = matches!(self.mode, Mode::Normal) && self.tab == Tab::Hosts;
        let no_host = on_hosts && self.selected_host().is_none();
        let off = |key: &str| match key {
            "^P" | "^T" | "^E" | "^O" | "^F" => no_host,
            "^L" => on_hosts && !self.can_pick_options(),
            "Enter" => no_host && self.filter_text().trim().is_empty(),
            _ => false,
        };
        let mut spans = vec![Span::raw(" ")];
        for (key, desc) in hints {
            let key_style = if off(key) { desc_style } else { key_style };
            spans.push(Span::styled(key, key_style));
            spans.push(Span::styled(format!(" {desc} "), desc_style));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), bottom);
    }
}
