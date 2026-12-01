//! The Queue popup, opened over the playback screen: the Tracks to come,
//! read-only.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::Color;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::search_popup::{CARD_HEIGHT, CARD_MARGIN, Rows, track_card};
use super::{icons, theme};
use crate::deezer::{Track, TrackId};

pub struct QueuePopup {
    open: bool,
    /// Index of the first Track shown, once scrolled.
    first: usize,
    /// How many cards the last frame had room for, so that scrolling stops
    /// once the last Track is in view.
    visible_cards: Cell<usize>,
}

impl QueuePopup {
    pub fn new() -> Self {
        Self {
            open: false,
            first: 0,
            visible_cards: Cell::new(1),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.first = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Whether the popup used `key`; the others are left to the playback
    /// screen. `upcoming`: how many Tracks the Queue holds.
    pub fn handle_key(&mut self, key: KeyEvent, upcoming: usize) -> bool {
        match key.code {
            KeyCode::Esc | KeyCode::Char('u') => self.close(),
            KeyCode::Down | KeyCode::Char('j') => {
                let last_first = upcoming.saturating_sub(self.visible_cards.get());
                self.first = (self.first + 1).min(last_first);
            }
            KeyCode::Up | KeyCode::Char('k') => self.first = self.first.saturating_sub(1),
            _ => return false,
        }
        true
    }

    /// `upcoming`: the Tracks of the Queue, in the order they will play.
    /// `accent`: what the panel is tinted from. `playing`: the Track now
    /// playing, marked if it is queued again.
    pub fn render(
        &self,
        frame: &mut Frame,
        area: Rect,
        upcoming: &[&Track],
        accent: Color,
        playing: Option<TrackId>,
    ) {
        let [popup] = Layout::horizontal([Constraint::Percentage(70)])
            .flex(Flex::Center)
            .areas(area);
        let [popup] = Layout::vertical([Constraint::Percentage(80)])
            .flex(Flex::Center)
            .areas(popup);
        let inner = theme::render_panel(frame, popup, accent);
        frame.render_widget(
            Span::styled(
                format!(" {} Queue ", icons::QUEUE),
                theme::title(theme::DEFAULT_ACCENT),
            ),
            popup,
        );

        if upcoming.is_empty() {
            let empty = Line::styled(format!("{CARD_MARGIN}Nothing is queued"), theme::dimmed());
            frame.render_widget(empty, inner);
            return;
        }
        let visible_cards = usize::from(inner.height / CARD_HEIGHT).max(1);
        self.visible_cards.set(visible_cards);
        // The Queue shrinks as Tracks are played, so a scroll position kept
        // from before may now be past the end.
        let first = self.first.min(upcoming.len().saturating_sub(visible_cards));
        let rows = Rows::new(inner, accent, playing);
        let lines: Vec<_> = upcoming
            .iter()
            .skip(first)
            .take(visible_cards)
            .flat_map(|track| rows.card(&track_card(track), false))
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }
}
