//! The Library popup, opened over the playback screen: the Listener's
//! Favorites, then the Tracks of the entry opened.

use std::time::Instant;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::empty_state::EmptyState;
use super::footer::{self, KeyHint};
use super::search_popup::{Rows, failure, favorites_card, notice, scrolled_to, track_card};
use super::{icons, theme};
use crate::deezer::{FavoriteIds, PlaylistId, Track, TrackId};

pub struct LibraryPopup {
    open: bool,
    /// The fetch whose answers may be shown; answers to any other are
    /// stale. Each opening of the popup, and of an entry, is a new fetch.
    latest: FetchId,
    favorites: Entry<FavoriteIds>,
    /// Index of the selected entry: the Favorites first.
    selected: usize,
    /// The Tracks of the entry opened, shown in place of the entries.
    opened: Option<FavoritesView>,
}

/// Identifies one fetch of the Library or of an entry's Tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchId(u64);

/// Something of the Library asked of Deezer.
enum Entry<T> {
    Loading(Request),
    Loaded(T),
    Failed(String),
}

#[derive(Clone, Copy)]
enum Request {
    /// To be sent at this time.
    Due(Instant),
    Sent,
}

impl Request {
    fn is_due(self, now: Instant) -> bool {
        matches!(self, Self::Due(due) if due <= now)
    }
}

/// The Favorites, opened. Their Tracks are asked for one batch at a time,
/// and shown once all of them have come, so that whatever is queued from
/// them is the whole list.
struct FavoritesView {
    ids: FavoriteIds,
    tracks: Entry<Vec<Track>>,
    /// The Tracks of the batches received so far.
    received: Vec<Track>,
    /// Index of the batch asked for next, or awaited.
    batch: usize,
    selected: usize,
}

/// A request to Deezer the popup waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryRequest {
    FavoriteIds(FetchId),
    /// Batch `batch` of the Favorites' Tracks: those `ids` name.
    FavoriteTracks {
        fetch: FetchId,
        batch: usize,
        ids: Vec<TrackId>,
    },
}

/// What Deezer answered to a [`LibraryRequest`].
#[derive(Debug)]
pub enum LibraryAnswer {
    FavoriteIds(FavoriteIds),
    Tracks(Vec<Track>),
}

/// Whether the popup used a key, or left it to the rest of the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryKey {
    Handled,
    Ignored,
    /// The Listener chose to play the Favorites `tracks` from the one at
    /// `start`; the popup has closed.
    PlayFavorites {
        playlist_id: PlaylistId,
        tracks: Vec<Track>,
        start: usize,
    },
}

impl LibraryPopup {
    pub fn new(now: Instant) -> Self {
        Self {
            open: false,
            latest: FetchId(0),
            favorites: Entry::Loading(Request::Due(now)),
            selected: 0,
            opened: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the popup on its entries, fetched anew so that changes made in
    /// other Deezer clients show.
    pub fn open(&mut self, now: Instant) {
        self.open = true;
        self.latest = self.next_fetch();
        self.favorites = Entry::Loading(Request::Due(now));
        self.selected = 0;
        self.opened = None;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn next_fetch(&self) -> FetchId {
        FetchId(self.latest.0 + 1)
    }

    pub fn handle_key(&mut self, key: KeyEvent, now: Instant) -> LibraryKey {
        if key.code == KeyCode::Char('b') {
            self.close();
            return LibraryKey::Handled;
        }
        if let Some(view) = &mut self.opened {
            match key.code {
                KeyCode::Esc => self.opened = None,
                KeyCode::Down | KeyCode::Char('j') => view.select_next(),
                KeyCode::Up | KeyCode::Char('k') => view.selected = view.selected.saturating_sub(1),
                KeyCode::Enter => {
                    if let Entry::Loaded(tracks) = &view.tracks
                        && tracks
                            .get(view.selected)
                            .is_some_and(|track| track.playable)
                    {
                        let outcome = LibraryKey::PlayFavorites {
                            playlist_id: view.ids.playlist_id,
                            tracks: tracks.clone(),
                            start: view.selected,
                        };
                        self.close();
                        return outcome;
                    }
                }
                _ => return LibraryKey::Ignored,
            }
            return LibraryKey::Handled;
        }
        match key.code {
            KeyCode::Esc => self.close(),
            // The Favorites are the only entry for now.
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Up | KeyCode::Char('k') => {}
            KeyCode::Enter => {
                if let Entry::Loaded(ids) = &self.favorites {
                    let ids = ids.clone();
                    self.latest = self.next_fetch();
                    let tracks = if ids.is_empty() {
                        Entry::Loaded(Vec::new())
                    } else {
                        Entry::Loading(Request::Due(now))
                    };
                    self.opened = Some(FavoritesView {
                        ids,
                        tracks,
                        received: Vec::new(),
                        batch: 0,
                        selected: 0,
                    });
                }
            }
            _ => return LibraryKey::Ignored,
        }
        LibraryKey::Handled
    }

    /// The next request the popup waits on that is due now, if any.
    pub fn due_request(&self, now: Instant) -> Option<LibraryRequest> {
        if !self.open {
            return None;
        }
        if let Entry::Loading(request) = self.favorites
            && request.is_due(now)
        {
            return Some(LibraryRequest::FavoriteIds(self.latest));
        }
        let view = self.opened.as_ref()?;
        match view.tracks {
            Entry::Loading(request) if request.is_due(now) => {
                let ids = view.ids.batches().nth(view.batch)?;
                Some(LibraryRequest::FavoriteTracks {
                    fetch: self.latest,
                    batch: view.batch,
                    ids: ids.to_vec(),
                })
            }
            _ => None,
        }
    }

    pub fn request_sent(&mut self, request: &LibraryRequest) {
        if let Some(awaiting) = self.awaiting(request) {
            *awaiting = Request::Sent;
        }
    }

    /// Records that `request` must wait until `until` to be sent again, if
    /// its answer is still awaited.
    pub fn request_postponed(&mut self, request: &LibraryRequest, until: Instant) {
        if let Some(awaiting) = self.awaiting(request) {
            *awaiting = Request::Due(until);
        }
    }

    /// Takes in Deezer's answer to `request`, or why there is none, unless
    /// it is stale.
    pub fn receive(
        &mut self,
        request: &LibraryRequest,
        answer: Result<LibraryAnswer, String>,
        now: Instant,
    ) {
        if !matches!(self.awaiting(request), Some(Request::Sent)) {
            return;
        }
        match (request, answer) {
            (LibraryRequest::FavoriteIds(_), Ok(LibraryAnswer::FavoriteIds(ids))) => {
                self.favorites = Entry::Loaded(ids);
            }
            (LibraryRequest::FavoriteIds(_), Err(message)) => {
                self.favorites = Entry::Failed(message);
            }
            (LibraryRequest::FavoriteTracks { .. }, Ok(LibraryAnswer::Tracks(tracks))) => {
                if let Some(view) = &mut self.opened {
                    view.received.extend(tracks);
                    view.batch += 1;
                    view.tracks = if view.batch < view.ids.batches().count() {
                        Entry::Loading(Request::Due(now))
                    } else {
                        Entry::Loaded(view.ids.newest_first(std::mem::take(&mut view.received)))
                    };
                }
            }
            (LibraryRequest::FavoriteTracks { .. }, Err(message)) => {
                if let Some(view) = &mut self.opened {
                    view.tracks = Entry::Failed(message);
                }
            }
            (_, Ok(_)) => {}
        }
    }

    /// What awaits the answer to `request`, if it is still awaited.
    fn awaiting(&mut self, request: &LibraryRequest) -> Option<&mut Request> {
        match request {
            LibraryRequest::FavoriteIds(fetch) if *fetch == self.latest => {
                match &mut self.favorites {
                    Entry::Loading(awaiting) => Some(awaiting),
                    _ => None,
                }
            }
            LibraryRequest::FavoriteTracks { fetch, batch, .. } if *fetch == self.latest => {
                match self.opened.as_mut()? {
                    FavoritesView {
                        tracks: Entry::Loading(awaiting),
                        batch: awaited,
                        ..
                    } if awaited == batch => Some(awaiting),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub fn key_hints(&self) -> Vec<KeyHint> {
        footer::library_keys(self.opened.is_some())
    }

    /// `accent` marks the selection; `playing` is the Track now playing,
    /// marked wherever it is listed.
    pub fn render(&self, frame: &mut Frame, area: Rect, accent: Color, playing: Option<TrackId>) {
        let title = match self.opened {
            Some(_) => format!(" {} Library · Favorites ", icons::LIBRARY),
            None => format!(" {} Library ", icons::LIBRARY),
        };
        let (_, inner) = theme::render_popup(frame, area, title, accent);
        let rows = Rows::new(inner, accent, playing);
        match &self.opened {
            Some(view) => view.render(frame, inner, rows, accent),
            None => self.render_entries(frame, inner, rows),
        }
    }

    fn render_entries(&self, frame: &mut Frame, area: Rect, rows: Rows) {
        let details = match &self.favorites {
            Entry::Loading(_) => "Loading…".to_owned(),
            Entry::Loaded(ids) => format!("{} Tracks", ids.len()),
            Entry::Failed(_) => "Could not be loaded".to_owned(),
        };
        let mut lines = Vec::from(rows.card(&favorites_card(details), self.selected == 0));
        if let Entry::Failed(message) = &self.favorites {
            lines.push(Line::default());
            lines.push(failure(format!(
                "Your Library could not be loaded. {message}"
            )));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }
}

impl FavoritesView {
    fn select_next(&mut self) {
        if let Entry::Loaded(tracks) = &self.tracks
            && self.selected + 1 < tracks.len()
        {
            self.selected += 1;
        }
    }

    fn render(&self, frame: &mut Frame, area: Rect, rows: Rows, accent: Color) {
        let lines = match &self.tracks {
            Entry::Loading(_) => vec![notice(
                Some(icons::LOADING),
                "Loading your Favorites…".to_owned(),
                theme::dimmed(),
            )],
            Entry::Failed(message) => vec![failure(format!(
                "Your Favorites could not be loaded. {message}"
            ))],
            Entry::Loaded(tracks) if tracks.is_empty() => {
                let empty = EmptyState {
                    icon: Some(icons::HEART),
                    title: "No Favorites yet".to_owned(),
                    explanation: vec![Line::raw(
                        "The Tracks you mark as Favorites in Deezer show here",
                    )],
                    hints: vec![KeyHint {
                        key: "Esc",
                        action: "Back",
                    }],
                };
                empty.render(frame, area, accent);
                return;
            }
            Entry::Loaded(tracks) => {
                let mut lines = Vec::new();
                let mut selection_end = 0;
                for (index, track) in tracks.iter().enumerate() {
                    lines.extend(rows.card(&track_card(track), index == self.selected));
                    if index == self.selected {
                        selection_end = lines.len();
                    }
                }
                frame.render_widget(scrolled_to(lines, selection_end, area), area);
                return;
            }
        };
        frame.render_widget(Paragraph::new(lines), area);
    }
}
