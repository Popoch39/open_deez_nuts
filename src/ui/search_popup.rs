//! The search popup, opened over the playback screen.

use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Position, Rect};
use ratatui::style::Color;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::footer::{self, KeyHint};
use super::{icons, theme};
use crate::deezer::{self, Album, Track};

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
    /// Index of the selected result: Tracks first, then Albums.
    selected: usize,
    /// The Album opened from the results, shown in their place.
    album: Option<AlbumView>,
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
    /// The Listener chose to play Album `tracks` from the one at `start`;
    /// the popup has closed.
    PlayAlbum {
        tracks: Vec<Track>,
        start: usize,
    },
}

enum Results {
    Idle,
    Loading,
    Loaded {
        tracks: Vec<Track>,
        albums: Albums,
    },
    Failed(String),
    /// Deezer could not be reached; the query waits for the network.
    Offline,
}

/// The Albums matching the search, asked for once its Tracks have come, so
/// that a search that cannot reach Deezer costs a single request.
enum Albums {
    /// To be asked for at this time; `None`: right away.
    Due(Option<Instant>),
    Sent,
    Loaded(Vec<Album>),
    Failed(String),
}

/// One of the loaded results.
enum Entry<'a> {
    Track(&'a Track),
    Album(&'a Album),
}

struct AlbumView {
    album: Album,
    tracks: AlbumTracks,
    selected: usize,
}

enum AlbumTracks {
    /// To be asked for at this time.
    Due(Instant),
    Sent,
    Loaded(Vec<Track>),
    Failed(String),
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
            album: None,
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
        if self.album.is_some() {
            return footer::album_keys();
        }
        let enter = match self.selected_entry() {
            Some(Entry::Album(_)) => "Open",
            Some(Entry::Track(_)) | None => "Play",
        };
        match self.focus {
            Focus::Field => footer::search_field_keys(enter),
            Focus::Results => footer::search_results_keys(enter),
        }
    }

    fn selected_entry(&self) -> Option<Entry<'_>> {
        let Results::Loaded { tracks, albums } = &self.results else {
            return None;
        };
        match tracks.get(self.selected) {
            Some(track) => Some(Entry::Track(track)),
            None => match albums {
                Albums::Loaded(albums) => {
                    albums.get(self.selected - tracks.len()).map(Entry::Album)
                }
                _ => None,
            },
        }
    }

    fn result_count(&self) -> usize {
        match &self.results {
            Results::Loaded { tracks, albums } => {
                let albums = match albums {
                    Albums::Loaded(albums) => albums.len(),
                    _ => 0,
                };
                tracks.len() + albums
            }
            _ => 0,
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent, now: Instant) -> KeyOutcome {
        if let Some(view) = &mut self.album {
            return match view.handle_key(key) {
                AlbumKey::Back => {
                    self.album = None;
                    KeyOutcome::Handled
                }
                AlbumKey::Outcome(outcome) => {
                    if matches!(outcome, KeyOutcome::PlayAlbum { .. }) {
                        self.open = false;
                    }
                    outcome
                }
            };
        }
        match (self.focus, key.code) {
            (_, KeyCode::Esc) => self.open = false,
            (_, KeyCode::Enter) => match self.selected_entry() {
                Some(Entry::Track(track)) if track.playable => {
                    let track = track.clone();
                    self.open = false;
                    return KeyOutcome::Play(track);
                }
                Some(Entry::Album(album)) => {
                    self.album = Some(AlbumView {
                        album: album.clone(),
                        tracks: AlbumTracks::Due(now),
                        selected: 0,
                    });
                }
                Some(Entry::Track(_)) | None => {}
            },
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
        if self.selected + 1 < self.result_count() {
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
            Ok(tracks) => Results::Loaded {
                tracks,
                albums: Albums::Due(None),
            },
            Err(error) => Results::Failed(error.to_string()),
        };
    }

    /// The query whose Albums are to be asked for now, if any.
    pub fn due_album_search(&self, now: Instant) -> Option<&str> {
        match &self.results {
            Results::Loaded {
                albums: Albums::Due(due),
                ..
            } if due.is_none_or(|due| due <= now) => Some(&self.searched),
            _ => None,
        }
    }

    /// Records that the Albums of the shown search were asked for.
    pub fn album_search_sent(&mut self) -> SearchId {
        if let Results::Loaded { albums, .. } = &mut self.results {
            *albums = Albums::Sent;
        }
        self.latest
    }

    /// Records that the Albums of the shown search must wait until `until`.
    pub fn album_search_postponed(&mut self, until: Instant) {
        if let Results::Loaded { albums, .. } = &mut self.results {
            *albums = Albums::Due(Some(until));
        }
    }

    pub fn receive_albums(&mut self, search: SearchId, result: Result<Vec<Album>, deezer::Error>) {
        if search != self.latest {
            return;
        }
        if let Results::Loaded { albums, .. } = &mut self.results
            && matches!(albums, Albums::Sent)
        {
            *albums = match result {
                Ok(found) => Albums::Loaded(found),
                Err(error) => Albums::Failed(error.to_string()),
            };
        }
    }

    /// The opened Album whose Tracks are to be asked for now, if any.
    pub fn due_album(&self, now: Instant) -> Option<u64> {
        let view = self.album.as_ref()?;
        matches!(view.tracks, AlbumTracks::Due(due) if due <= now).then_some(view.album.id)
    }

    /// Records that the Tracks of the due Album were asked for.
    pub fn album_sent(&mut self) {
        if let Some(view) = &mut self.album {
            view.tracks = AlbumTracks::Sent;
        }
    }

    /// Records that the Tracks of the due Album must wait until `until`.
    pub fn album_postponed(&mut self, until: Instant) {
        if let Some(view) = &mut self.album {
            view.tracks = AlbumTracks::Due(until);
        }
    }

    /// Shows the Tracks of Album `album_id`, if it is still the one open
    /// and waiting for them.
    pub fn receive_album(&mut self, album_id: u64, result: Result<Vec<Track>, deezer::Error>) {
        if let Some(view) = &mut self.album
            && view.album.id == album_id
            && matches!(view.tracks, AlbumTracks::Sent)
        {
            view.tracks = match result {
                Ok(tracks) => AlbumTracks::Loaded(tracks),
                Err(error) => AlbumTracks::Failed(error.to_string()),
            };
        }
    }

    /// Dims Track `track_id` in the results and in the opened Album, now
    /// that it is known not to play.
    pub fn mark_unplayable(&mut self, track_id: u64) {
        let in_results = match &mut self.results {
            Results::Loaded { tracks, .. } => tracks.as_mut_slice(),
            _ => &mut [],
        };
        let in_album = match &mut self.album {
            Some(AlbumView {
                tracks: AlbumTracks::Loaded(tracks),
                ..
            }) => tracks.as_mut_slice(),
            _ => &mut [],
        };
        for track in in_results
            .iter_mut()
            .chain(in_album.iter_mut())
            .filter(|track| track.id == track_id)
        {
            track.playable = false;
        }
    }

    fn next_id(&self) -> SearchId {
        SearchId(self.latest.0 + 1)
    }

    /// `accent` marks the selected result.
    pub fn render(&self, frame: &mut Frame, area: Rect, accent: Color) {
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
        if let Some(view) = &self.album {
            view.render(frame, inner, accent);
            return;
        }

        let [field, _, results] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        self.render_field(frame, field);
        self.render_results(frame, results, accent);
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

    fn render_results(&self, frame: &mut Frame, area: Rect, accent: Color) {
        let lines = match &self.results {
            Results::Idle => Vec::new(),
            Results::Loading => SKELETON_WIDTHS
                .iter()
                .flat_map(|&(name, details)| skeleton_card(name, details))
                .collect(),
            Results::Loaded { tracks, albums } => {
                self.render_loaded(frame, area, accent, tracks, albums);
                return;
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

    /// The Tracks, then the Albums, each under a heading.
    fn render_loaded(
        &self,
        frame: &mut Frame,
        area: Rect,
        accent: Color,
        tracks: &[Track],
        albums: &Albums,
    ) {
        let mut lines = vec![heading("Tracks")];
        let mut selection_end = 0;
        if tracks.is_empty() {
            lines.push(empty_section("Tracks", &self.searched));
        }
        for (index, track) in tracks.iter().enumerate() {
            let selected = index == self.selected;
            lines.extend(track_card(track, selected.then_some(accent)));
            if selected {
                selection_end = lines.len();
            }
        }
        lines.extend([Line::default(), heading("Albums")]);
        match albums {
            Albums::Due(_) | Albums::Sent => {
                let (name, details) = SKELETON_WIDTHS[0];
                lines.extend(skeleton_card(name, details));
            }
            Albums::Loaded(albums) if albums.is_empty() => {
                lines.push(empty_section("Albums", &self.searched));
            }
            Albums::Loaded(albums) => {
                for (index, album) in albums.iter().enumerate() {
                    let selected = tracks.len() + index == self.selected;
                    lines.extend(album_card(album, selected.then_some(accent)));
                    if selected {
                        selection_end = lines.len();
                    }
                }
            }
            Albums::Failed(message) => lines.push(Line::styled(
                format!("{CARD_MARGIN}Albums could not be found. {message}"),
                theme::dimmed(),
            )),
        }
        frame.render_widget(scrolled_to(lines, selection_end, area), area);
    }
}

/// What an opened Album makes of a key.
enum AlbumKey {
    /// Back to the results.
    Back,
    Outcome(KeyOutcome),
}

impl AlbumView {
    fn handle_key(&mut self, key: KeyEvent) -> AlbumKey {
        let tracks = match &self.tracks {
            AlbumTracks::Loaded(tracks) => tracks.as_slice(),
            _ => &[],
        };
        match key.code {
            KeyCode::Esc => return AlbumKey::Back,
            KeyCode::Enter
                if tracks
                    .get(self.selected)
                    .is_some_and(|track| track.playable) =>
            {
                return AlbumKey::Outcome(KeyOutcome::PlayAlbum {
                    tracks: tracks.to_vec(),
                    start: self.selected,
                });
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected + 1 < tracks.len() {
                    self.selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Enter => {}
            _ => return AlbumKey::Outcome(KeyOutcome::Ignored),
        }
        AlbumKey::Outcome(KeyOutcome::Handled)
    }

    /// The Album's name and details, then its Tracks in order.
    fn render(&self, frame: &mut Frame, area: Rect, accent: Color) {
        let [header, _, list] = Layout::vertical([
            Constraint::Length(CARD_HEIGHT),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(area);
        let [name, details] = album_card(&self.album, None);
        frame.render_widget(Paragraph::new(vec![name, details]), header);
        let lines = match &self.tracks {
            AlbumTracks::Due(_) | AlbumTracks::Sent => SKELETON_WIDTHS
                .iter()
                .flat_map(|&(name, details)| skeleton_card(name, details))
                .collect(),
            AlbumTracks::Failed(message) => vec![Line::styled(
                format!("{CARD_MARGIN}{message}"),
                theme::dimmed(),
            )],
            AlbumTracks::Loaded(tracks) => {
                let lines: Vec<_> = tracks
                    .iter()
                    .enumerate()
                    .flat_map(|(index, track)| {
                        album_track_card(
                            index + 1,
                            track,
                            (index == self.selected).then_some(accent),
                        )
                    })
                    .collect();
                let selection_end = (self.selected + 1) * usize::from(CARD_HEIGHT);
                frame.render_widget(scrolled_to(lines, selection_end, list), list);
                return;
            }
        };
        frame.render_widget(Paragraph::new(lines), list);
    }
}

/// `lines`, scrolled just enough for the line before `selection_end` to
/// show in `area`.
fn scrolled_to(lines: Vec<Line<'_>>, selection_end: usize, area: Rect) -> Paragraph<'_> {
    let offset = selection_end.saturating_sub(usize::from(area.height));
    Paragraph::new(lines).scroll((u16::try_from(offset).unwrap_or(u16::MAX), 0))
}

fn heading(name: &'static str) -> Line<'static> {
    Line::styled(format!("{CARD_MARGIN}{name}"), theme::dimmed())
}

fn empty_section(kind: &str, searched: &str) -> Line<'static> {
    Line::styled(
        format!("{CARD_MARGIN}No {kind} match “{searched}”"),
        theme::dimmed(),
    )
}

pub(super) const CARD_HEIGHT: u16 = 2;

/// Two lines: the name in bold, then the Artist, Album and duration dimmed.
/// `selected`: the accent it is marked with when it is the selected one.
pub(super) fn track_card(track: &Track, selected: Option<Color>) -> [Line<'_>; 2] {
    let details = format!(
        "{} · {} · {}",
        track.artist,
        track.album,
        format_duration(track.duration)
    );
    card(track.title.clone(), details, selected, track.playable)
}

/// A Track within its Album: its number on the Album, and no Album name.
fn album_track_card(number: usize, track: &Track, selected: Option<Color>) -> [Line<'static>; 2] {
    let details = format!("{} · {}", track.artist, format_duration(track.duration));
    card(
        format!("{number}. {}", track.title),
        details,
        selected,
        track.playable,
    )
}

fn album_card(album: &Album, selected: Option<Color>) -> [Line<'static>; 2] {
    let details = format!("{} · {} Tracks", album.artist, album.track_count);
    card(album.title.clone(), details, selected, true)
}

/// A Track known not to play is dimmed whole.
fn card(
    name: String,
    details: String,
    selected: Option<Color>,
    playable: bool,
) -> [Line<'static>; 2] {
    let (margin, name_style) = match selected {
        Some(accent) => (
            Span::styled(SELECTED_MARGIN, theme::title(accent)),
            theme::title(accent),
        ),
        None => (Span::raw(CARD_MARGIN), theme::bold()),
    };
    let name_style = if playable {
        name_style
    } else {
        theme::dimmed()
    };
    [
        Line::from(vec![margin.clone(), Span::styled(name, name_style)]),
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
