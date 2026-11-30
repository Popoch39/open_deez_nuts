//! The search popup, opened over the playback screen.

use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::{icons, theme};
use crate::deezer::{self, Track};

/// How long typing must pause before the query is sent, so that a word
/// typed quickly costs one request instead of one per letter.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Identifies one sent search, so that its response can be told apart from
/// the responses to the searches sent before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchId(u64);

pub struct SearchPopup {
    open: bool,
    query: String,
    /// When the pending query is due to be sent, if one is pending.
    send_at: Option<Instant>,
    /// The search whose response may be shown; responses to any other are
    /// stale.
    latest: SearchId,
    results: Results,
}

enum Results {
    Idle,
    Loading,
    Loaded(Vec<Track>),
    Failed(String),
}

impl SearchPopup {
    /// Open, so that the Listener can type a search as soon as the player
    /// starts.
    pub fn new() -> Self {
        Self {
            open: true,
            query: String::new(),
            send_at: None,
            latest: SearchId(0),
            results: Results::Idle,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn handle_key(&mut self, key: KeyEvent, now: Instant) {
        match key.code {
            KeyCode::Esc => self.open = false,
            KeyCode::Char(character) => {
                self.query.push(character);
                self.query_changed(now);
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.query_changed(now);
            }
            _ => {}
        }
    }

    fn query_changed(&mut self, now: Instant) {
        if self.query.trim().is_empty() {
            self.send_at = None;
            self.latest = self.next_id();
            self.results = Results::Idle;
        } else {
            self.send_at = Some(now + DEBOUNCE);
        }
    }

    /// The query to send now that typing has paused, if any.
    pub fn due_search(&self, now: Instant) -> Option<&str> {
        self.send_at
            .is_some_and(|send_at| send_at <= now)
            .then_some(self.query.trim())
    }

    /// Records that the due search was sent.
    pub fn search_sent(&mut self) -> SearchId {
        self.send_at = None;
        self.latest = self.next_id();
        self.results = Results::Loading;
        self.latest
    }

    pub fn receive(&mut self, search: SearchId, result: Result<Vec<Track>, deezer::Error>) {
        if search != self.latest {
            return;
        }
        self.results = match result {
            Ok(tracks) => Results::Loaded(tracks),
            Err(error) => Results::Failed(error.to_string()),
        };
    }

    fn next_id(&self) -> SearchId {
        SearchId(self.latest.0 + 1)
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

        let [field, _, results] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        self.render_field(frame, field);
        self.render_results(frame, results);
    }

    fn render_field(&self, frame: &mut Frame, area: Rect) {
        let prompt = format!(" {} ", icons::SEARCH);
        let width = prompt.chars().count() + self.query.chars().count();
        frame.render_widget(
            Line::from(vec![
                Span::styled(prompt, theme::title(theme::DEFAULT_ACCENT)),
                Span::raw(self.query.as_str()),
            ]),
            area,
        );
        let cursor_x = area.x.saturating_add(u16::try_from(width).unwrap_or(u16::MAX));
        frame.set_cursor_position(Position::new(cursor_x.min(area.right()), area.y));
    }

    fn render_results(&self, frame: &mut Frame, area: Rect) {
        let lines = match &self.results {
            Results::Idle | Results::Loading => Vec::new(),
            Results::Loaded(tracks) => tracks
                .iter()
                .map(|track| Line::raw(track.title.as_str()))
                .collect(),
            Results::Failed(message) => vec![Line::styled(message.as_str(), theme::dimmed())],
        };
        frame.render_widget(Paragraph::new(lines), area);
    }
}
