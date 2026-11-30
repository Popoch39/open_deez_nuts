//! The search popup, opened over the playback screen.

use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::footer::{self, KeyHint};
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
    focus: Focus,
    query: String,
    /// When the pending query is due to be sent, if one is pending.
    send_at: Option<Instant>,
    /// The search whose response may be shown; responses to any other are
    /// stale.
    latest: SearchId,
    /// The query the shown results answer.
    searched: String,
    results: Results,
    /// Index of the selected Track in the loaded results.
    selected: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// Every printable key is text; only the arrows move the selection.
    Field,
    /// Arrows and vim keys navigate, and single letters are commands.
    Results,
}

/// Whether the popup used a key, or left it to the rest of the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOutcome {
    Handled,
    Ignored,
    /// The Listener chose this Track to play; the popup has closed.
    Play(Track),
}

enum Results {
    Idle,
    Loading,
    Loaded(Vec<Track>),
    Failed(String),
    /// Deezer could not be reached; the query waits for the network.
    Offline,
}

impl SearchPopup {
    /// Open, so that the Listener can type a search as soon as the player
    /// starts.
    pub fn new() -> Self {
        Self {
            open: true,
            focus: Focus::Field,
            query: String::new(),
            send_at: None,
            latest: SearchId(0),
            searched: String::new(),
            results: Results::Idle,
            selected: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.focus = Focus::Field;
    }

    /// The query the shown results answer.
    pub fn searched(&self) -> &str {
        &self.searched
    }

    /// The keys available in the part of the popup that has focus.
    pub fn key_hints(&self) -> Vec<KeyHint> {
        match self.focus {
            Focus::Field => footer::search_field_keys(),
            Focus::Results => footer::search_results_keys(),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent, now: Instant) -> KeyOutcome {
        match (self.focus, key.code) {
            (_, KeyCode::Esc) => self.open = false,
            (_, KeyCode::Enter) => {
                if let Results::Loaded(tracks) = &self.results
                    && let Some(track) = tracks.get(self.selected)
                    && track.playable
                {
                    self.open = false;
                    return KeyOutcome::Play(track.clone());
                }
            }
            (Focus::Field, KeyCode::Tab) => self.focus = Focus::Results,
            (Focus::Results, KeyCode::Tab | KeyCode::Char('/')) => self.focus = Focus::Field,
            (_, KeyCode::Down) | (Focus::Results, KeyCode::Char('j')) => self.select_next(),
            (_, KeyCode::Up) | (Focus::Results, KeyCode::Char('k')) => self.select_previous(),
            (Focus::Field, KeyCode::Char(character)) => {
                self.query.push(character);
                self.query_changed(now);
            }
            (Focus::Field, KeyCode::Backspace) => {
                self.query.pop();
                self.query_changed(now);
            }
            (Focus::Field, _) => {}
            (Focus::Results, _) => return KeyOutcome::Ignored,
        }
        KeyOutcome::Handled
    }

    fn select_next(&mut self) {
        if let Results::Loaded(tracks) = &self.results
            && self.selected + 1 < tracks.len()
        {
            self.selected += 1;
        }
    }

    fn select_previous(&mut self) {
        self.selected = self.selected.saturating_sub(1);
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
        self.searched = self.query.trim().to_owned();
        self.latest = self.next_id();
        self.results = Results::Loading;
        self.latest
    }

    /// Records that the due search must wait until `until` to be sent.
    pub fn search_postponed(&mut self, until: Instant) {
        self.send_at = Some(until);
        self.results = Results::Loading;
    }

    /// Deezer is unreachable: the pending query, if any, is sent at
    /// `retry_at` instead, and the results say why they are not coming.
    pub fn search_offline(&mut self, retry_at: Instant) {
        self.send_at = Some(retry_at);
        self.results = Results::Offline;
    }

    /// Whether `search` is the last one sent, whose response may be shown.
    pub fn is_latest(&self, search: SearchId) -> bool {
        search == self.latest
    }

    pub fn receive(&mut self, search: SearchId, result: Result<Vec<Track>, deezer::Error>) {
        if search != self.latest {
            return;
        }
        self.selected = 0;
        self.results = match result {
            Ok(tracks) => Results::Loaded(tracks),
            Err(error) => Results::Failed(error.to_string()),
        };
    }

    /// Dims Track `track_id` in the results, now that it is known not to
    /// play.
    pub fn mark_unplayable(&mut self, track_id: u64) {
        if let Results::Loaded(tracks) = &mut self.results {
            for track in tracks.iter_mut().filter(|track| track.id == track_id) {
                track.playable = false;
            }
        }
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
        let cursor_x = area
            .x
            .saturating_add(u16::try_from(width).unwrap_or(u16::MAX));
        frame.set_cursor_position(Position::new(cursor_x.min(area.right()), area.y));
    }

    fn render_results(&self, frame: &mut Frame, area: Rect) {
        let lines = match &self.results {
            Results::Idle => Vec::new(),
            Results::Loading => SKELETON_WIDTHS
                .iter()
                .flat_map(|&(name, details)| skeleton_card(name, details))
                .collect(),
            Results::Loaded(tracks) if tracks.is_empty() => vec![Line::styled(
                format!("{CARD_MARGIN}No Tracks match “{}”", self.searched),
                theme::dimmed(),
            )],
            Results::Loaded(tracks) => {
                let visible_cards = usize::from(area.height / CARD_HEIGHT).max(1);
                let first = self.selected.saturating_sub(visible_cards - 1);
                tracks
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take(visible_cards)
                    .flat_map(|(index, track)| track_card(track, index == self.selected))
                    .collect()
            }
            Results::Failed(message) => vec![Line::styled(
                format!("{CARD_MARGIN}{message}"),
                theme::dimmed(),
            )],
            Results::Offline => vec![
                Line::styled(
                    format!("{CARD_MARGIN}{} Offline", icons::OFFLINE),
                    theme::title(theme::RED),
                ),
                Line::styled(
                    format!("{CARD_MARGIN}Results will appear once Deezer is reachable again"),
                    theme::dimmed(),
                ),
            ],
        };
        frame.render_widget(Paragraph::new(lines), area);
    }
}

pub(super) const CARD_HEIGHT: u16 = 2;

/// Two lines: the name in bold, then the Artist, Album and duration dimmed.
/// A Track known not to play is dimmed whole.
pub(super) fn track_card(track: &Track, selected: bool) -> [Line<'_>; 2] {
    let (margin, name_style) = if selected {
        (
            Span::styled(SELECTED_MARGIN, theme::title(theme::DEFAULT_ACCENT)),
            theme::title(theme::DEFAULT_ACCENT),
        )
    } else {
        (Span::raw(CARD_MARGIN), theme::bold())
    };
    let name_style = if track.playable {
        name_style
    } else {
        theme::dimmed()
    };
    let details = format!(
        "{} · {} · {}",
        track.artist,
        track.album,
        format_duration(track.duration)
    );
    [
        Line::from(vec![
            margin.clone(),
            Span::styled(track.title.as_str(), name_style),
        ]),
        Line::from(vec![margin, Span::styled(details, theme::dimmed())]),
    ]
}

pub(super) const CARD_MARGIN: &str = "  ";
const SELECTED_MARGIN: &str = "▌ ";

/// Name and details widths of the placeholder cards, uneven so that they
/// read as text to come rather than as a bar.
const SKELETON_WIDTHS: [(usize, usize); 4] = [(24, 36), (18, 30), (28, 34), (16, 26)];

fn skeleton_card(name_width: usize, details_width: usize) -> [Line<'static>; 2] {
    [name_width, details_width].map(|width| {
        Line::from(vec![
            Span::raw(CARD_MARGIN),
            Span::styled("▒".repeat(width), theme::border()),
        ])
    })
}

fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
