//! The search popup, opened over the playback screen.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::{icons, theme};

pub struct SearchPopup {
    open: bool,
    query: String,
}

impl SearchPopup {
    /// Open, so that the Listener can type a search as soon as the player
    /// starts.
    pub fn new() -> Self {
        Self {
            open: true,
            query: String::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.open = false,
            KeyCode::Char(character) => self.query.push(character),
            KeyCode::Backspace => {
                self.query.pop();
            }
            _ => {}
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let [popup] = Layout::horizontal([Constraint::Percentage(70)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Percentage(80)])
            .flex(Flex::Center)
            .areas(popup);
        frame.render_widget(Clear, popup);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::border())
            .style(theme::base())
            .title(Span::styled(
                format!(" {} Search ", icons::SEARCH),
                theme::title(theme::DEFAULT_ACCENT),
            ));
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let [field, _results] =
            Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
        let prompt = format!(" {} ", icons::SEARCH);
        let cursor_x = field.x + (prompt.chars().count() + self.query.chars().count()) as u16;
        frame.render_widget(
            Line::from(vec![
                Span::styled(prompt, theme::title(theme::DEFAULT_ACCENT)),
                Span::raw(self.query.as_str()),
            ]),
            field,
        );
        frame.set_cursor_position(Position::new(cursor_x.min(field.right()), field.y));
    }
}
