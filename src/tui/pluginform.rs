//! The popup that adds a plugin: how sx reaches it (a command, or a WebSocket URL), where it is, and
//! for a WebSocket the variable that holds the token. sx starts the plugin to read its name, and then
//! asks the user to allow it.

use super::hostedit::ACCENT;
use super::*;
use crate::plugin::spec::{PluginSpec, check_command, check_url};

const LABEL_W: u16 = 16;
const POPUP_W: u16 = 78;

const TRANSPORT: usize = 0;
const TARGET: usize = 1;
const TOKEN: usize = 2;

#[derive(Clone, Debug)]
pub(super) struct PluginForm {
    /// A WebSocket server at a URL. Without it, the plugin is a command.
    websocket: bool,
    target: Editor,
    token: Editor,
    focus: usize,
}

impl PluginForm {
    pub(super) fn new() -> PluginForm {
        PluginForm { websocket: false, target: Editor::from_text(""), token: Editor::from_text(""), focus: TARGET }
    }

    /// The plugin that the form describes, or why it cannot be one.
    pub(super) fn spec(&self, home: &std::path::Path) -> Result<PluginSpec, String> {
        let target = self.target.lines[0].trim();
        if self.websocket {
            check_url(target)?;
            let token = self.token.lines[0].trim();
            let token = if token.is_empty() { None } else { Some(crate::plugin::secret::seal(home, token)?) };
            Ok(PluginSpec { url: Some(target.to_string()), token, ..PluginSpec::default() })
        } else {
            let command: Vec<String> = target.split_whitespace().map(String::from).collect();
            check_command(&command)?;
            Ok(PluginSpec { command, ..PluginSpec::default() })
        }
    }

    /// The fields that can have the focus: the token is for a WebSocket only.
    fn fields(&self) -> usize {
        if self.websocket { 3 } else { 2 }
    }

    fn editor(&mut self) -> Option<&mut Editor> {
        match self.focus {
            TARGET => Some(&mut self.target),
            TOKEN => Some(&mut self.token),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn is_websocket(&self) -> bool {
        self.websocket
    }

    fn set_websocket(&mut self, websocket: bool) {
        self.websocket = websocket;
        self.focus = self.focus.min(self.fields() - 1);
    }
}

impl App {
    pub(super) fn on_key_plugin_form(&mut self, k: KeyEvent, mut form: PluginForm) {
        match k.code {
            KeyCode::Esc => return,
            KeyCode::Enter => match form.spec(&self.dir).and_then(|spec| self.start_add(spec)) {
                Ok(()) => return,
                Err(e) => self.fail(e),
            },
            KeyCode::Tab | KeyCode::Down => form.focus = (form.focus + 1) % form.fields(),
            KeyCode::BackTab | KeyCode::Up => form.focus = (form.focus + form.fields() - 1) % form.fields(),
            _ if form.focus == TRANSPORT => match k.code {
                KeyCode::Left => form.set_websocket(false),
                KeyCode::Right => form.set_websocket(true),
                KeyCode::Char(' ') => form.set_websocket(!form.websocket),
                _ => {}
            },
            _ => {
                if let Some(e) = form.editor() {
                    edit_key(e, k);
                }
            }
        }
        self.mode = Mode::PluginForm(Box::new(form));
    }

    pub(super) fn on_mouse_plugin_form(&mut self, mut form: PluginForm, (x, y): (u16, u16), click: bool) {
        let fields = self.hits.plug_form_fields;
        if click && inside(fields, x, y) {
            let row = (y - fields.y) as usize;
            if row < form.fields() {
                form.focus = row;
                let text_x = fields.x + 1 + LABEL_W;
                if row == TRANSPORT {
                    // The two choices sit side by side after the label. A click elsewhere on the row only focuses it.
                    if (text_x..text_x + STDIO_W - 3).contains(&x) {
                        form.set_websocket(false);
                    } else if (text_x + STDIO_W..text_x + STDIO_W + WEBSOCKET_W).contains(&x) {
                        form.set_websocket(true);
                    }
                } else if let Some(e) = form.editor() {
                    e.click(x.saturating_sub(text_x) as usize, 0);
                    self.text_drag = Some(TextDrag::PluginForm);
                }
            }
        }
        self.mode = Mode::PluginForm(Box::new(form));
    }

    /// Selects in the focused field of the form while the mouse drags.
    pub(super) fn drag_plugin_form_text(&mut self, x: u16) {
        let fields = self.hits.plug_form_fields;
        let start = fields.x + 1 + LABEL_W;
        let len = fields.width.saturating_sub(1 + LABEL_W);
        let dx = if x < start {
            -1
        } else if x >= start.saturating_add(len) {
            len as isize
        } else {
            (x - start) as isize
        };
        if let Mode::PluginForm(form) = &mut self.mode
            && let Some(e) = form.editor()
        {
            e.drag(dx, 0);
        }
    }

    pub(super) fn draw_plugin_form(&mut self, f: &mut Frame, body: Rect, form: &PluginForm) {
        let rows = form.fields() as u16;
        // The popup keeps its height when the token row comes and goes, so it does not move.
        let area = self.dragged_popup_area(body, POPUP_W, 3 + 4);
        f.render_widget(ratatui::widgets::Clear, area);
        let block = Block::bordered().title(" Add plugin ").border_style(Style::new().fg(ACCENT));
        let inner = block.inner(area);
        f.render_widget(block, area);
        self.hits.form_area = area;
        self.hits.plug_form_fields = Rect::new(inner.x, inner.y, inner.width, rows);

        let dim = Style::new().add_modifier(Modifier::DIM);
        let accent = Style::new().fg(ACCENT);
        let label = |text: &str, row: usize| {
            let style = if form.focus == row { accent.add_modifier(Modifier::BOLD) } else { Style::new() };
            Span::styled(format!(" {text:<w$}", w = LABEL_W as usize), style)
        };
        let choice = |on: bool, text: &str| {
            let style = if on { Style::new().fg(Color::Green) } else { dim };
            Span::styled(format!("({}) {text}", if on { "•" } else { " " }), style)
        };
        let mut lines =
            vec![Line::from(vec![label("Transport", TRANSPORT), choice(!form.websocket, "stdio"), Span::raw("   "), choice(form.websocket, "WebSocket")])];
        let mut cursor = None;
        let text_x = inner.x + 1 + LABEL_W;
        let mut text_row = |lines: &mut Vec<Line<'static>>, name: &str, row: usize, e: &Editor, hint: &str, enabled: bool| {
            let mut spans = vec![label(name, row)];
            if e.lines[0].is_empty() {
                spans.push(Span::styled(hint.to_string(), dim));
            } else if row == TOKEN {
                // The token is not shown.
                spans.push(Span::raw("•".repeat(e.lines[0].chars().count().saturating_sub(e.left))));
            } else {
                spans.extend(super::hostedit::field_spans(e));
            }
            if form.focus == row && enabled {
                cursor = Some((text_x + (e.col - e.left) as u16, inner.y + row as u16));
            }
            lines.push(Line::from(spans));
        };
        let (name, hint) = if form.websocket { ("URL", "wss://host/path") } else { ("Command", "the program and its arguments") };
        text_row(&mut lines, name, TARGET, &form.target, hint, true);
        if form.websocket {
            text_row(&mut lines, "Token", TOKEN, &form.token, "none: type one only if the server asks for it", true);
        } else {
            // The hints keep their place at the bottom.
            lines.push(Line::raw(""));
        }
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            Span::raw(" "),
            Span::styled("Enter", accent.add_modifier(Modifier::BOLD)),
            Span::styled(" add  ", dim),
            Span::styled("Esc", accent.add_modifier(Modifier::BOLD)),
            Span::styled(" cancel  ", dim),
            Span::styled("Tab", accent.add_modifier(Modifier::BOLD)),
            Span::styled(" next field", dim),
        ]));
        f.render_widget(Paragraph::new(lines), inner);
        if let Some(at) = cursor {
            f.set_cursor_position(at);
        }
    }
}

/// The width of the first choice, `(•) stdio`, and the gap after it.
const STDIO_W: u16 = 12;
/// The width of the second choice, `( ) WebSocket`.
const WEBSOCKET_W: u16 = 13;
