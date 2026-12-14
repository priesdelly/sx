//! Settings tab: the options that are for every host, kept in `config.toml`.

use super::*;
use ratatui::widgets::Wrap;

/// The keep-alive values that the page steps through, in seconds. `0` is off. Any other value in
/// `config.toml` still works, and the next step goes to the next value in the list.
const KEEP_ALIVE_STEPS: [u32; 6] = [0, 15, 30, 60, 120, 300];
/// The same for the time a session must last before a broken connection is asked about. `0` is never.
const RECONNECT_STEPS: [u32; 6] = [0, 10, 30, 60, 120, 300];

/// Width of the name column.
const NAME_WIDTH: usize = 25;

/// Width of a value, so that the units line up: `  0 s`, ` 60 s`, `120 s`, `never`.
const VALUE_WIDTH: usize = 5;

const ROWS: usize = 3;
const WHEEL: usize = 0;
const KEEP_ALIVE: usize = 1;
const RECONNECT: usize = 2;

/// The value after `now` in `steps`, or the one before it. The ends wrap round.
fn step(steps: &[u32], now: u32, forward: bool) -> u32 {
    if forward {
        steps.iter().copied().find(|s| *s > now).unwrap_or(steps[0])
    } else {
        steps.iter().rev().copied().find(|s| *s < now).unwrap_or(steps[steps.len() - 1])
    }
}

/// A row of the page.
struct Row {
    name: &'static str,
    /// The value as text.
    value: String,
    /// Whether the value is on, which shows it in green.
    on: bool,
    /// What the option does, shown under the rows while the row is selected.
    help: &'static str,
}

impl App {
    fn setting_rows(&self) -> [Row; ROWS] {
        let keep = self.cfg.keep_alive;
        let re = self.cfg.reconnect_after;
        [
            Row {
                name: "Invert the mouse wheel",
                value: if self.cfg.invert_scroll { "on" } else { "off" }.to_string(),
                on: self.cfg.invert_scroll,
                help: "Turn it on when the wheel or the trackpad scrolls the wrong way.",
            },
            Row {
                name: "Keep-alive",
                value: if keep == 0 { "off".to_string() } else { format!("{keep} s") },
                on: keep != 0,
                help: "Seconds between the messages that keep an idle session open. A host's own keep-alive wins, and so does a ServerAliveInterval in ~/.ssh/config.",
            },
            Row {
                name: "Ask to reconnect after",
                value: if re == 0 { "never".to_string() } else { format!("{re} s") },
                on: re != 0,
                help: "When a session ends with the ssh exit code 255 after at least this many seconds, sx asks to connect again. A shorter session means that ssh could not connect. A session with a remote command is never asked.",
            },
        ]
    }

    /// Changes the selected setting. `forward` steps a value on, and the other way steps it back.
    fn change_setting(&mut self, forward: bool) {
        match self.set_state.selected() {
            Some(WHEEL) => self.cfg.invert_scroll = !self.cfg.invert_scroll,
            Some(KEEP_ALIVE) => self.cfg.keep_alive = step(&KEEP_ALIVE_STEPS, self.cfg.keep_alive, forward),
            Some(RECONNECT) => self.cfg.reconnect_after = step(&RECONNECT_STEPS, self.cfg.reconnect_after, forward),
            _ => return,
        }
        self.save_cfg();
    }

    pub(super) fn on_key_settings(&mut self, k: KeyEvent) {
        if self.global_nav(k) {
            return;
        }
        match k.code {
            KeyCode::Up => Self::move_sel(&mut self.set_state, ROWS, -1),
            KeyCode::Down => Self::move_sel(&mut self.set_state, ROWS, 1),
            KeyCode::Left => self.change_setting(false),
            KeyCode::Right | KeyCode::Char(' ') | KeyCode::Enter => self.change_setting(true),
            KeyCode::Esc => self.quit = true,
            _ => {}
        }
    }

    pub(super) fn mouse_settings(&mut self, x: u16, y: u16, wheel: Option<isize>, click: bool) {
        if let Some(d) = wheel {
            return Self::move_sel(&mut self.set_state, ROWS, d);
        }
        let list = self.hits.set_list;
        if click && inside(list, x, y) {
            let i = (y - list.y) as usize;
            if i < ROWS {
                self.set_state.select(Some(i));
                if self.is_double_click(Tab::Settings, i) {
                    self.change_setting(true);
                }
            }
        }
    }

    /// Drawn like the Envs form: the name of the selected row is bold and cyan, a yes or no option is
    /// a `[x]` box, and a number shows its value.
    pub(super) fn draw_settings(&mut self, f: &mut Frame, area: Rect) {
        let dim = Style::new().add_modifier(Modifier::DIM);
        let block = Block::bordered().title(" Settings for all hosts ").border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        f.render_widget(block, area);
        let [list_a, help_a] = Layout::vertical([Constraint::Length(ROWS as u16), Constraint::Min(0)]).areas(inner);
        self.hits.set_list = list_a;
        let selected = self.set_state.selected();
        let rows = self.setting_rows();
        let lines: Vec<Line> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let at = selected == Some(i);
                let key = Span::styled(
                    format!(" {:<w$}", row.name, w = NAME_WIDTH),
                    if at { Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD) } else { dim },
                );
                let mark = Style::new().fg(if row.on { Color::Green } else { Color::DarkGray });
                let mark = if at { mark.add_modifier(Modifier::REVERSED) } else { mark };
                let value = if i == WHEEL { (if row.on { "[x]" } else { "[ ]" }).to_string() } else { row.value.clone() };
                let value = format!(" {value:>VALUE_WIDTH$} ");
                Line::from(vec![key, Span::styled(value, mark)])
            })
            .collect();
        f.render_widget(Paragraph::new(lines), list_a);
        if let Some(i) = selected {
            // The text sits in a box one column in from the left, so a wrapped line starts under the first.
            let [rule_a, text_a] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(help_a);
            f.render_widget(Paragraph::new(Line::styled("─".repeat(inner.width as usize), dim)), rule_a);
            let text_a = Rect { x: text_a.x + 1, width: text_a.width.saturating_sub(1), ..text_a };
            f.render_widget(Paragraph::new(Line::styled(rows[i].help, dim)).wrap(Wrap { trim: false }), text_a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn keep_alive_steps_wrap_round_and_pass_a_value_from_the_file() {
        let s = &super::KEEP_ALIVE_STEPS;
        assert_eq!(step(s, 0, true), 15);
        assert_eq!(step(s, 300, true), 0);
        assert_eq!(step(s, 0, false), 300);
        assert_eq!(step(s, 45, true), 60);
        assert_eq!(step(s, 45, false), 30);
    }
}
