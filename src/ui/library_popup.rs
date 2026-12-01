//! The Library popup, opened over the playback screen: the Listener's
//! Favorites and Playlists, then the Tracks of the entry opened.

use std::time::Instant;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::empty_state::EmptyState;
use super::footer::{self, KeyHint};
use super::search_popup::{
    Rows, failure, favorites_card, notice, playlist_card, scrolled_to, track_card,
};
use super::{icons, theme};
use crate::deezer::{FavoriteIds, Playlist, PlaylistId, Track, TrackId};

pub struct LibraryPopup {
    open: bool,
    /// How many fetches were started, the last one included.
    fetches: u64,
    /// The fetch of the entries whose answers may be shown; answers to any
    /// other are stale. Each opening of the popup is a new fetch.
    latest: FetchId,
    favorites: Entry<FavoriteIds>,
    playlists: Entry<Vec<Playlist>>,
    /// Index of the selected entry: the Favorites first, then the
    /// Playlists.
    selected: usize,
    /// The Tracks of the entry opened, shown in place of the entries.
    opened: Option<TracksView>,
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

/// An entry of the Library, opened on its Tracks.
struct TracksView {
    of: Opened,
    /// The fetch of these Tracks; answers to any other are stale.
    fetch: FetchId,
    tracks: Entry<Vec<Track>>,
    selected: usize,
}

/// The entry a [`TracksView`] lists the Tracks of.
enum Opened {
    /// The Favorites' Tracks are asked for one batch at a time, and shown
    /// once all of them have come, so that whatever is queued from them is
    /// the whole list.
    Favorites {
        ids: FavoriteIds,
        /// The Tracks of the batches received so far.
        received: Vec<Track>,
        /// Index of the batch asked for next, or awaited.
        batch: usize,
    },
    /// A Playlist's Tracks come whole, in one answer.
    Playlist(Playlist),
}

/// A request to Deezer the popup waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryRequest {
    FavoriteIds(FetchId),
    Playlists(FetchId),
    /// Batch `batch` of the Favorites' Tracks: those `ids` name.
    FavoriteTracks {
        fetch: FetchId,
        batch: usize,
        ids: Vec<TrackId>,
    },
    PlaylistTracks {
        fetch: FetchId,
        playlist_id: PlaylistId,
    },
}

/// What Deezer answered to a [`LibraryRequest`].
#[derive(Debug)]
pub enum LibraryAnswer {
    FavoriteIds(FavoriteIds),
    Playlists(Vec<Playlist>),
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
    /// The Listener chose to play the `tracks` of Playlist `playlist_id`
    /// from the one at `start`; the popup has closed.
    PlayPlaylist {
        playlist_id: PlaylistId,
        tracks: Vec<Track>,
        start: usize,
    },
}

impl LibraryPopup {
    pub fn new(now: Instant) -> Self {
        Self {
            open: false,
            fetches: 0,
            latest: FetchId(0),
            favorites: Entry::Loading(Request::Due(now)),
            playlists: Entry::Loading(Request::Due(now)),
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
        self.latest = self.new_fetch();
        self.favorites = Entry::Loading(Request::Due(now));
        self.playlists = Entry::Loading(Request::Due(now));
        self.selected = 0;
        self.opened = None;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn new_fetch(&mut self) -> FetchId {
        self.fetches += 1;
        FetchId(self.fetches)
    }

    /// The Favorites, then each Playlist once they have come.
    fn entry_count(&self) -> usize {
        match &self.playlists {
            Entry::Loaded(playlists) => 1 + playlists.len(),
            Entry::Loading(_) | Entry::Failed(_) => 1,
        }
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
                    if let Some(outcome) = view.play() {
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
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected + 1 < self.entry_count() {
                    self.selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Enter => self.open_selected(now),
            _ => return LibraryKey::Ignored,
        }
        LibraryKey::Handled
    }

    /// Opens the selected entry on its Tracks, once the entry has come.
    fn open_selected(&mut self, now: Instant) {
        let (of, tracks) = match self.selected.checked_sub(1) {
            None => {
                let Entry::Loaded(ids) = &self.favorites else {
                    return;
                };
                let tracks = if ids.is_empty() {
                    Entry::Loaded(Vec::new())
                } else {
                    Entry::Loading(Request::Due(now))
                };
                let of = Opened::Favorites {
                    ids: ids.clone(),
                    received: Vec::new(),
                    batch: 0,
                };
                (of, tracks)
            }
            Some(index) => {
                let Entry::Loaded(playlists) = &self.playlists else {
                    return;
                };
                let Some(playlist) = playlists.get(index) else {
                    return;
                };
                let of = Opened::Playlist(playlist.clone());
                (of, Entry::Loading(Request::Due(now)))
            }
        };
        self.opened = Some(TracksView {
            of,
            fetch: self.new_fetch(),
            tracks,
            selected: 0,
        });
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
        if let Entry::Loading(request) = self.playlists
            && request.is_due(now)
        {
            return Some(LibraryRequest::Playlists(self.latest));
        }
        let view = self.opened.as_ref()?;
        match view.tracks {
            Entry::Loading(request) if request.is_due(now) => match &view.of {
                Opened::Favorites { ids, batch, .. } => {
                    let ids = ids.batches().nth(*batch)?;
                    Some(LibraryRequest::FavoriteTracks {
                        fetch: view.fetch,
                        batch: *batch,
                        ids: ids.to_vec(),
                    })
                }
                Opened::Playlist(playlist) => Some(LibraryRequest::PlaylistTracks {
                    fetch: view.fetch,
                    playlist_id: playlist.id,
                }),
            },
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
            (LibraryRequest::Playlists(_), Ok(LibraryAnswer::Playlists(playlists))) => {
                self.playlists = Entry::Loaded(playlists);
            }
            (LibraryRequest::Playlists(_), Err(message)) => {
                self.playlists = Entry::Failed(message);
            }
            (
                LibraryRequest::FavoriteTracks { .. } | LibraryRequest::PlaylistTracks { .. },
                Ok(LibraryAnswer::Tracks(tracks)),
            ) => {
                if let Some(view) = &mut self.opened {
                    view.receive(tracks, now);
                }
            }
            (
                LibraryRequest::FavoriteTracks { .. } | LibraryRequest::PlaylistTracks { .. },
                Err(message),
            ) => {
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
            LibraryRequest::Playlists(fetch) if *fetch == self.latest => {
                match &mut self.playlists {
                    Entry::Loading(awaiting) => Some(awaiting),
                    _ => None,
                }
            }
            LibraryRequest::FavoriteTracks { fetch, batch, .. } => match self.opened.as_mut()? {
                TracksView {
                    of: Opened::Favorites { batch: awaited, .. },
                    fetch: opened,
                    tracks: Entry::Loading(awaiting),
                    ..
                } if opened == fetch && awaited == batch => Some(awaiting),
                _ => None,
            },
            LibraryRequest::PlaylistTracks { fetch, .. } => match self.opened.as_mut()? {
                TracksView {
                    of: Opened::Playlist(_),
                    fetch: opened,
                    tracks: Entry::Loading(awaiting),
                    ..
                } if opened == fetch => Some(awaiting),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn key_hints(&self) -> Vec<KeyHint> {
        footer::library_keys(self.opened.is_some())
    }

    /// `accent` marks the selection; `playing` is the Track now playing,
    /// marked wherever it is listed.
    pub fn render(&self, frame: &mut Frame, area: Rect, accent: Color, playing: Option<TrackId>) {
        let title = match &self.opened {
            Some(TracksView {
                of: Opened::Favorites { .. },
                ..
            }) => format!(" {} Library · Favorites ", icons::LIBRARY),
            Some(TracksView {
                of: Opened::Playlist(playlist),
                ..
            }) => format!(" {} Library · {} ", icons::LIBRARY, playlist.title),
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
        let mut selection_end = lines.len();
        match &self.playlists {
            Entry::Loading(_) => {
                lines.push(Line::default());
                lines.push(notice(
                    Some(icons::LOADING),
                    "Loading your Playlists…".to_owned(),
                    theme::dimmed(),
                ));
            }
            Entry::Loaded(playlists) if playlists.is_empty() => {
                lines.push(Line::default());
                lines.push(notice(
                    Some(icons::PLAYLIST),
                    "No Playlists yet: those you create or follow in Deezer show here".to_owned(),
                    theme::dimmed(),
                ));
            }
            Entry::Loaded(playlists) => {
                for (index, playlist) in playlists.iter().enumerate() {
                    let selected = self.selected == index + 1;
                    lines.extend(rows.card(&playlist_card(playlist), selected));
                    if selected {
                        selection_end = lines.len();
                    }
                }
            }
            Entry::Failed(_) => {}
        }
        // Said once, whichever part of the Library failed.
        let failed = self.favorites.failure().or(self.playlists.failure());
        if let Some(message) = failed {
            lines.push(Line::default());
            lines.push(failure(format!(
                "Your Library could not be loaded. {message}"
            )));
        }
        frame.render_widget(scrolled_to(lines, selection_end, area), area);
    }
}

impl<T> Entry<T> {
    fn failure(&self) -> Option<&str> {
        match self {
            Self::Failed(message) => Some(message),
            Self::Loading(_) | Self::Loaded(_) => None,
        }
    }
}

impl TracksView {
    fn select_next(&mut self) {
        if let Entry::Loaded(tracks) = &self.tracks
            && self.selected + 1 < tracks.len()
        {
            self.selected += 1;
        }
    }

    /// What starting the selected Track plays, if it can be started.
    fn play(&self) -> Option<LibraryKey> {
        let Entry::Loaded(tracks) = &self.tracks else {
            return None;
        };
        if !tracks
            .get(self.selected)
            .is_some_and(|track| track.playable)
        {
            return None;
        }
        let (tracks, start) = (tracks.clone(), self.selected);
        Some(match &self.of {
            Opened::Favorites { ids, .. } => LibraryKey::PlayFavorites {
                playlist_id: ids.playlist_id,
                tracks,
                start,
            },
            Opened::Playlist(playlist) => LibraryKey::PlayPlaylist {
                playlist_id: playlist.id,
                tracks,
                start,
            },
        })
    }

    fn receive(&mut self, tracks: Vec<Track>, now: Instant) {
        match &mut self.of {
            Opened::Favorites {
                ids,
                received,
                batch,
            } => {
                received.extend(tracks);
                *batch += 1;
                self.tracks = if *batch < ids.batches().count() {
                    Entry::Loading(Request::Due(now))
                } else {
                    Entry::Loaded(ids.newest_first(std::mem::take(received)))
                };
            }
            Opened::Playlist(_) => self.tracks = Entry::Loaded(tracks),
        }
    }

    fn render(&self, frame: &mut Frame, area: Rect, rows: Rows, accent: Color) {
        let favorites = matches!(self.of, Opened::Favorites { .. });
        let lines = match &self.tracks {
            Entry::Loading(_) => {
                let text = if favorites {
                    "Loading your Favorites…"
                } else {
                    "Loading the Tracks…"
                };
                vec![notice(
                    Some(icons::LOADING),
                    text.to_owned(),
                    theme::dimmed(),
                )]
            }
            Entry::Failed(message) => {
                let what = if favorites {
                    "Your Favorites"
                } else {
                    "This Playlist"
                };
                vec![failure(format!("{what} could not be loaded. {message}"))]
            }
            Entry::Loaded(tracks) if tracks.is_empty() => {
                let (icon, title, explanation) = if favorites {
                    (
                        icons::HEART,
                        "No Favorites yet",
                        "The Tracks you mark as Favorites in Deezer show here",
                    )
                } else {
                    (
                        icons::PLAYLIST,
                        "This Playlist is empty",
                        "The Tracks added to it in Deezer show here",
                    )
                };
                let empty = EmptyState {
                    icon: Some(icon),
                    title: title.to_owned(),
                    explanation: vec![Line::raw(explanation)],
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
