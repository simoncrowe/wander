//! Minimal single-line text inputs grouped into a modal form.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use crate::cities::{self, City};

/// A single-line text input. `cursor` is a character index.
#[derive(Debug, Clone, Default)]
pub struct Input {
    value: String,
    cursor: usize,
}

impl Input {
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.chars().count();
        Input { value, cursor }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set(&mut self, value: impl Into<String>) {
        *self = Input::new(value);
    }

    fn byte_index(&self, char_index: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_index)
            .map_or(self.value.len(), |(i, _)| i)
    }

    fn len(&self) -> usize {
        self.value.chars().count()
    }

    /// Handle an editing key. Returns false if the key is not an edit.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('u') if ctrl => {
                self.value.clear();
                self.cursor = 0;
            }
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.len(),
            KeyCode::Char(c) if !ctrl => {
                let at = self.byte_index(self.cursor);
                self.value.insert(at, c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                let at = self.byte_index(self.cursor);
                self.value.remove(at);
            }
            KeyCode::Delete if self.cursor < self.len() => {
                let at = self.byte_index(self.cursor);
                self.value.remove(at);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.len(),
            KeyCode::Backspace | KeyCode::Delete => {}
            _ => return false,
        }
        true
    }
}

#[derive(Debug, Clone)]
pub struct Field {
    pub label: &'static str,
    pub hint: &'static str,
    pub input: Input,
    /// Whether the user has changed the value, rather than it being filled in.
    edited: bool,
}

impl Field {
    pub fn new(label: &'static str, hint: &'static str, value: impl Into<String>) -> Self {
        Field {
            label,
            hint,
            input: Input::new(value),
            edited: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormEvent {
    None,
    Submit,
    Cancel,
}

/// Links a place field to a timezone field: typing a place looks it up in
/// the built-in city list and fills in the timezone, unless the user has
/// typed one themselves.
#[derive(Debug, Clone)]
pub struct ZoneLookup {
    place: usize,
    zone: usize,
    matches: Vec<&'static City>,
    pick: usize,
    zone_edited: bool,
}

const LOOKUP_LIMIT: usize = 20;

#[derive(Debug, Clone)]
pub struct Form {
    pub title: String,
    pub fields: Vec<Field>,
    pub focus: usize,
    pub error: Option<String>,
    lookup: Option<ZoneLookup>,
}

impl Form {
    pub fn new(title: impl Into<String>, fields: Vec<Field>) -> Self {
        Form {
            title: title.into(),
            fields,
            focus: 0,
            error: None,
            lookup: None,
        }
    }

    /// Fill field `zone` from places typed into field `place`.
    pub fn with_zone_lookup(mut self, place: usize, zone: usize) -> Self {
        let matches = cities::search(self.value(place), LOOKUP_LIMIT);
        self.lookup = Some(ZoneLookup {
            place,
            zone,
            matches,
            pick: 0,
            zone_edited: false,
        });
        self
    }

    /// Re-run the lookup after the place changed, and apply the best match.
    fn place_changed(&mut self) {
        let Some(lookup) = &mut self.lookup else {
            return;
        };
        lookup.matches = cities::search(self.fields[lookup.place].input.value(), LOOKUP_LIMIT);
        lookup.pick = 0;
        if !lookup.zone_edited
            && let Some(city) = lookup.matches.first()
        {
            self.fields[lookup.zone].input.set(city.timezone);
        }
    }

    /// Choose the next (or previous) matching place.
    fn cycle_pick(&mut self, forward: bool) {
        let Some(lookup) = &mut self.lookup else {
            return;
        };
        let n = lookup.matches.len();
        if n == 0 {
            return;
        }
        lookup.pick = if forward {
            (lookup.pick + 1) % n
        } else {
            (lookup.pick + n - 1) % n
        };
        lookup.zone_edited = false;
        let zone = lookup.matches[lookup.pick].timezone;
        self.fields[lookup.zone].input.set(zone);
    }

    /// The line describing the lookup state, shown under the fields.
    fn lookup_note(&self) -> Option<Line<'static>> {
        let lookup = self.lookup.as_ref()?;
        let muted = Style::new().fg(Color::DarkGray);
        if self.fields[lookup.place].input.value().trim().is_empty() {
            return Some(Line::styled("Type a place to look up its time zone", muted));
        }
        let Some(city) = lookup.matches.get(lookup.pick) else {
            return Some(Line::styled(
                "Not in the city list: enter a time zone such as Europe/Paris",
                muted,
            ));
        };
        let mut spans = vec![
            Span::raw("≈ "),
            Span::raw(city.label()).fg(Color::Cyan),
            Span::raw(format!(" · {}", city.timezone)),
        ];
        if lookup.matches.len() > 1 {
            spans.push(Span::styled(
                format!("  ({}/{}, Ctrl+N/P)", lookup.pick + 1, lookup.matches.len()),
                muted,
            ));
        }
        Some(Line::from(spans))
    }

    pub fn value(&self, index: usize) -> &str {
        self.fields[index].input.value().trim()
    }

    /// Fill in a field on the user's behalf, unless they have edited it.
    pub fn suggest(&mut self, index: usize, value: &str) {
        let field = &mut self.fields[index];
        if !field.edited && field.input.value() != value {
            field.input.set(value);
        }
    }

    /// Report a validation error and move focus to the offending field.
    pub fn fail(&mut self, index: usize, message: impl Into<String>) {
        self.focus = index;
        self.error = Some(message.into());
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> FormEvent {
        let n = self.fields.len();
        match key.code {
            KeyCode::Esc => return FormEvent::Cancel,
            KeyCode::Enter => return FormEvent::Submit,
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1) % n,
            KeyCode::BackTab | KeyCode::Up => self.focus = (self.focus + n - 1) % n,
            KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.cycle_pick(true)
            }
            KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.cycle_pick(false)
            }
            _ => {
                let field = &mut self.fields[self.focus];
                let before = field.input.value().to_owned();
                if field.input.handle_key(key) {
                    field.edited |= field.input.value() != before;
                    self.error = None;
                    match &mut self.lookup {
                        Some(l) if l.place == self.focus => self.place_changed(),
                        Some(l) if l.zone == self.focus => l.zone_edited = true,
                        _ => {}
                    }
                }
            }
        }
        FormEvent::None
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let label_width = self.fields.iter().map(|f| f.label.len()).max().unwrap_or(0) as u16 + 2;
        let note = self.lookup_note();
        let extra = u16::from(note.is_some());
        let height = self.fields.len() as u16 + 5 + extra;
        let area = centered(area, 76, height);
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(Color::Cyan))
            .title(Line::from(format!(" {} ", self.title)).bold());
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let rows = Layout::vertical(std::iter::repeat_n(
            Constraint::Length(1),
            self.fields.len() + 3 + extra as usize,
        ))
        .split(inner);

        for (i, field) in self.fields.iter().enumerate() {
            let focused = i == self.focus;
            let [label_area, input_area] =
                Layout::horizontal([Constraint::Length(label_width), Constraint::Fill(1)])
                    .areas(rows[i]);
            let label_style = if focused {
                Style::new().fg(Color::Cyan).bold()
            } else {
                Style::new()
            };
            frame.render_widget(
                Span::styled(format!("{}:", field.label), label_style),
                label_area,
            );

            let value = field.input.value();
            let line = if value.is_empty() && !focused {
                Line::from(Span::styled(field.hint, Style::new().fg(Color::DarkGray)))
            } else if value.is_empty() {
                Line::from(Span::styled(
                    field.hint,
                    Style::new()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::ITALIC),
                ))
            } else {
                Line::from(value)
            };
            let style = if focused {
                Style::new().bg(Color::Rgb(40, 44, 52))
            } else {
                Style::new()
            };
            // Scroll so the cursor stays visible in narrow inputs.
            let width = input_area.width.max(1) as usize;
            let scroll = field.input.cursor.saturating_sub(width - 1);
            frame.render_widget(
                Paragraph::new(line).style(style).scroll((0, scroll as u16)),
                input_area,
            );
            if focused {
                let x = input_area.x + (field.input.cursor - scroll) as u16;
                frame.set_cursor_position((x, input_area.y));
            }
        }

        let mut row = self.fields.len() + 1;
        if let Some(note) = note {
            frame.render_widget(note, rows[row]);
            row += 1;
        }
        if let Some(error) = &self.error {
            frame.render_widget(
                Span::styled(error.as_str(), Style::new().fg(Color::Red)),
                rows[row],
            );
        }
        frame.render_widget(
            Line::from("Tab/↑↓ move · Enter save · Esc cancel").fg(Color::DarkGray),
            rows[row + 1],
        );
    }
}

/// A rectangle of at most `width` × `height`, centred in `area`.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn edits_multibyte_text_at_cursor() {
        let mut input = Input::new("Zürich");
        input.handle_key(key(KeyCode::Left));
        input.handle_key(key(KeyCode::Backspace));
        assert_eq!(input.value(), "Zürih");
        input.handle_key(key(KeyCode::Home));
        input.handle_key(key(KeyCode::Delete));
        assert_eq!(input.value(), "ürih");
        input.handle_key(key(KeyCode::Right));
        input.handle_key(key(KeyCode::Char('X')));
        assert_eq!(input.value(), "üXrih");
        input.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(input.value(), "");
    }

    fn type_into(form: &mut Form, text: &str) {
        for c in text.chars() {
            form.handle_key(key(KeyCode::Char(c)));
        }
    }

    #[test]
    fn place_lookup_fills_and_cycles_the_zone() {
        let mut form = Form::new(
            "T",
            vec![Field::new("Place", "", ""), Field::new("Zone", "", "UTC")],
        )
        .with_zone_lookup(0, 1);
        type_into(&mut form, "Portland");
        assert_eq!(form.value(1), "America/Los_Angeles");
        let ctrl_n = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL);
        form.handle_key(ctrl_n);
        assert_ne!(form.value(1), "America/Los_Angeles");
        assert_eq!(form.value(0), "Portland", "the place label is left alone");
    }

    #[test]
    fn typed_zone_is_not_overwritten_by_lookup() {
        let mut form = Form::new(
            "T",
            vec![Field::new("Place", "", ""), Field::new("Zone", "", "")],
        )
        .with_zone_lookup(0, 1);
        form.handle_key(key(KeyCode::Tab));
        type_into(&mut form, "Asia/Kolkata");
        form.handle_key(key(KeyCode::BackTab));
        type_into(&mut form, "Goa beach hut");
        assert_eq!(form.value(1), "Asia/Kolkata");
    }

    #[test]
    fn form_cycles_focus_and_reports_submit() {
        let mut form = Form::new("T", vec![Field::new("A", "", ""), Field::new("B", "", "")]);
        assert_eq!(form.handle_key(key(KeyCode::Tab)), FormEvent::None);
        assert_eq!(form.focus, 1);
        form.handle_key(key(KeyCode::Tab));
        assert_eq!(form.focus, 0);
        form.handle_key(key(KeyCode::BackTab));
        assert_eq!(form.focus, 1);
        form.handle_key(key(KeyCode::Char('x')));
        assert_eq!(form.value(1), "x");
        assert_eq!(form.handle_key(key(KeyCode::Enter)), FormEvent::Submit);
        assert_eq!(form.handle_key(key(KeyCode::Esc)), FormEvent::Cancel);
    }
}
