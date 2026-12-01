//! The search popup, opened over the playback screen.

use std::cell::Cell;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui_image::picker::Picker;

use super::cover::{self, Cover};
use super::empty_state::EmptyState;
use super::footer::{self, KeyHint};
use super::{icons, theme};
use crate::deezer::{self, Album, AlbumId, Artist, ArtistId, CoverId, Playlist, Track, TrackId};
use crate::search_cap::DAILY_SEARCHES;

/// How long typing must pause before the query is sent, so that a word
/// typed quickly costs one request instead of one per letter.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// How long the selection must stay on a result before its image is asked
/// for, so that scrolling through the results does not ask for each one.
const SELECTION_REST: Duration = Duration::from_millis(150);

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
    /// Index of the selected result: Tracks first, then Artists, then
    /// Albums.
    selected: usize,
    /// What was opened from the results, shown in their place, the last
    /// one on top: an Artist or an Album, or an Album of an Artist.
    views: Vec<View>,
    /// Why the count of today's searches could not be read or saved.
    cap_problem: Option<String>,
    /// The selected result's Cover or Picture, once asked for.
    preview: Option<Cover>,
    /// When the Listener last moved the selection.
    moved_at: Option<Instant>,
    /// Whether the last frame had room for the preview panel: images are
    /// only asked for when they can be seen.
    preview_shown: Cell<bool>,
    /// What the loading animations are timed from, so that they are drawn
    /// from the clock alone.
    epoch: Instant,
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
        album_id: AlbumId,
        tracks: Vec<Track>,
        start: usize,
    },
    /// The Listener chose to play Artist `artist_id`'s Top Tracks from the
    /// one at `start`; the popup has closed.
    PlayTopTracks {
        artist_id: ArtistId,
        tracks: Vec<Track>,
        start: usize,
    },
}

enum Results {
    Idle,
    Loading,
    Loaded {
        tracks: Vec<Track>,
        artists: Pending<Vec<Artist>>,
        albums: Pending<Vec<Album>>,
    },
    Failed(String),
    /// Deezer could not be reached; the query waits for the network.
    Offline,
    /// The day's searches are used up; the query waits until `until`.
    DailyLimitReached {
        until: Instant,
    },
}

/// Something asked of Deezer for the popup. The Artists and Albums matching
/// a search are asked for once its Tracks have come, so that a search that
/// cannot reach Deezer costs a single request.
enum Pending<T> {
    /// To be asked for at this time; `None`: right away.
    Due(Option<Instant>),
    Sent,
    Loaded(T),
    Failed(String),
}

impl<T> Pending<T> {
    fn is_due(&self, now: Instant) -> bool {
        matches!(self, Self::Due(due) if due.is_none_or(|due| due <= now))
    }

    /// Takes `result` in, if it is still awaited.
    fn receive(&mut self, result: Result<T, deezer::Error>) {
        if matches!(self, Self::Sent) {
            *self = match result {
                Ok(loaded) => Self::Loaded(loaded),
                Err(error) => Self::Failed(error.to_string()),
            };
        }
    }

    /// What is loaded made into something else, the rest as it is.
    fn map<U>(&self, change: impl FnOnce(&T) -> U) -> Pending<U> {
        match self {
            Self::Due(due) => Pending::Due(*due),
            Self::Sent => Pending::Sent,
            Self::Loaded(loaded) => Pending::Loaded(change(loaded)),
            Self::Failed(message) => Pending::Failed(message.clone()),
        }
    }
}

impl<T> Pending<Vec<T>> {
    fn loaded(&self) -> &[T] {
        match self {
            Self::Loaded(items) => items,
            _ => &[],
        }
    }
}

/// What the popup's requests do to whatever awaits their answer.
trait Awaiting {
    fn sent(&mut self);
    fn postpone(&mut self, until: Instant);
}

impl<T> Awaiting for Pending<T> {
    fn sent(&mut self) {
        *self = Self::Sent;
    }

    fn postpone(&mut self, until: Instant) {
        *self = Self::Due(Some(until));
    }
}

/// A request to Deezer's catalogue the popup waits on, besides the Tracks
/// of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueRequest {
    /// The Artists matching search `search`, for `query`.
    Artists {
        search: SearchId,
        query: String,
    },
    /// The Albums matching search `search`, for `query`.
    Albums {
        search: SearchId,
        query: String,
    },
    TopTracks(ArtistId),
    ArtistAlbums(Artist),
    AlbumTracks(AlbumId),
}

/// Deezer's answer to a [`CatalogueRequest`].
#[derive(Debug)]
pub enum CatalogueAnswer {
    Artists(SearchId, Result<Vec<Artist>, deezer::Error>),
    Albums(SearchId, Result<Vec<Album>, deezer::Error>),
    TopTracks(ArtistId, Result<Vec<Track>, deezer::Error>),
    ArtistAlbums(ArtistId, Result<Vec<Album>, deezer::Error>),
    AlbumTracks(AlbumId, Result<Vec<Track>, deezer::Error>),
}

/// What a request or an answer is about, for the popup to find what
/// awaits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Awaited {
    Artists(SearchId),
    Albums(SearchId),
    TopTracks(ArtistId),
    ArtistAlbums(ArtistId),
    AlbumTracks(AlbumId),
}

impl CatalogueRequest {
    pub fn awaited(&self) -> Awaited {
        match self {
            Self::Artists { search, .. } => Awaited::Artists(*search),
            Self::Albums { search, .. } => Awaited::Albums(*search),
            Self::TopTracks(artist_id) => Awaited::TopTracks(*artist_id),
            Self::ArtistAlbums(artist) => Awaited::ArtistAlbums(artist.id),
            Self::AlbumTracks(album_id) => Awaited::AlbumTracks(*album_id),
        }
    }
}

impl CatalogueAnswer {
    /// Why Deezer did not answer, if it did not.
    pub fn error(&self) -> Option<&deezer::Error> {
        match self {
            Self::Artists(_, result) => result.as_ref().err(),
            Self::Albums(_, result) | Self::ArtistAlbums(_, result) => result.as_ref().err(),
            Self::TopTracks(_, result) | Self::AlbumTracks(_, result) => result.as_ref().err(),
        }
    }

    pub fn awaited(&self) -> Awaited {
        match self {
            Self::Artists(search, _) => Awaited::Artists(*search),
            Self::Albums(search, _) => Awaited::Albums(*search),
            Self::TopTracks(artist_id, _) => Awaited::TopTracks(*artist_id),
            Self::ArtistAlbums(artist_id, _) => Awaited::ArtistAlbums(*artist_id),
            Self::AlbumTracks(album_id, _) => Awaited::AlbumTracks(*album_id),
        }
    }
}

/// One of the loaded results.
enum Entry<'a> {
    Track(&'a Track),
    Artist(&'a Artist),
    Album(&'a Album),
}

impl Entry<'_> {
    /// A Track's Album Cover, an Album's Cover or an Artist's Picture.
    fn cover(&self) -> Option<&CoverId> {
        match self {
            Self::Track(track) => track.cover.as_ref(),
            Self::Artist(artist) => artist.picture.as_ref(),
            Self::Album(album) => album.cover.as_ref(),
        }
    }

    fn card(&self) -> Card {
        match self {
            Self::Track(track) => track_card(track),
            Self::Artist(artist) => artist_card(artist),
            Self::Album(album) => album_card(album),
        }
    }
}

enum View {
    Artist(ArtistView),
    Album(AlbumView),
}

impl View {
    /// The opened Artist's Picture or Album's Cover, once asked for.
    fn image(&self) -> Option<&Cover> {
        match self {
            Self::Artist(view) => view.picture.as_ref(),
            Self::Album(view) => view.cover.as_ref(),
        }
    }

    /// Where the image is held once asked for, and the id it is asked for
    /// by, if the Artist or Album names one.
    fn image_mut(&mut self) -> (&mut Option<Cover>, Option<&CoverId>) {
        match self {
            Self::Artist(view) => (&mut view.picture, view.artist.picture.as_ref()),
            Self::Album(view) => (&mut view.cover, view.album.cover.as_ref()),
        }
    }

    fn card(&self) -> Card {
        match self {
            Self::Artist(view) => artist_card(&view.artist),
            Self::Album(view) => album_card(&view.album),
        }
    }
}

struct ArtistView {
    artist: Artist,
    /// The Artist's Picture, once asked for.
    picture: Option<Cover>,
    top_tracks: Pending<Vec<Track>>,
    albums: Pending<Vec<Album>>,
    /// Index of the selected entry: Top Tracks first, then Albums.
    selected: usize,
}

struct AlbumView {
    album: Album,
    /// The Album's Cover, once asked for.
    cover: Option<Cover>,
    tracks: Pending<Vec<Track>>,
    selected: usize,
}

impl SearchPopup {
    /// Open, so that the Listener can type a search as soon as the player
    /// starts.
    pub fn new(now: Instant) -> Self {
        Self {
            open: true,
            focus: Focus::Field,
            query: String::new(),
            send_at: None,
            latest: SearchId(0),
            searched: String::new(),
            results: Results::Idle,
            selected: 0,
            views: Vec::new(),
            cap_problem: None,
            preview: None,
            moved_at: None,
            preview_shown: Cell::new(false),
            epoch: now,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.focus = Focus::Field;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// The query the shown results answer.
    pub fn searched(&self) -> &str {
        &self.searched
    }

    /// The keys available in the part of the popup that has focus.
    pub fn key_hints(&self) -> Vec<KeyHint> {
        match self.views.last() {
            Some(View::Album(_)) => return footer::album_keys(),
            Some(View::Artist(view)) => return footer::artist_keys(view.enter_action()),
            None => {}
        }
        let enter = match self.selected_entry() {
            Some(Entry::Artist(_) | Entry::Album(_)) => "Open",
            Some(Entry::Track(_)) | None => "Play",
        };
        match self.focus {
            Focus::Field => footer::search_field_keys(enter),
            Focus::Results => footer::search_results_keys(enter),
        }
    }

    fn selected_entry(&self) -> Option<Entry<'_>> {
        let Results::Loaded {
            tracks,
            artists,
            albums,
        } = &self.results
        else {
            return None;
        };
        tracks
            .iter()
            .map(Entry::Track)
            .chain(artists.loaded().iter().map(Entry::Artist))
            .chain(albums.loaded().iter().map(Entry::Album))
            .nth(self.selected)
    }

    fn result_count(&self) -> usize {
        match &self.results {
            Results::Loaded {
                tracks,
                artists,
                albums,
            } => tracks.len() + artists.loaded().len() + albums.loaded().len(),
            _ => 0,
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent, now: Instant) -> KeyOutcome {
        if let Some(view) = self.views.last_mut() {
            let view_key = match view {
                View::Artist(view) => view.handle_key(key),
                View::Album(view) => view.handle_key(key),
            };
            return match view_key {
                ViewKey::Back => {
                    let held = self
                        .views
                        .pop()
                        .and_then(|mut view| view.image_mut().0.take());
                    // Back on the results, the opened entry is the selected
                    // one again: its image need not be fetched anew.
                    if self.views.is_empty() {
                        self.preview = held;
                    }
                    KeyOutcome::Handled
                }
                ViewKey::Open(album) => {
                    self.views.push(View::Album(AlbumView::new(album, now)));
                    KeyOutcome::Handled
                }
                ViewKey::Outcome(outcome) => {
                    if matches!(
                        outcome,
                        KeyOutcome::PlayAlbum { .. } | KeyOutcome::PlayTopTracks { .. }
                    ) {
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
                Some(Entry::Artist(artist)) => {
                    let artist = artist.clone();
                    let picture = take_matching(&mut self.preview, artist.picture.as_ref());
                    self.views.push(View::Artist(ArtistView {
                        artist,
                        picture,
                        top_tracks: Pending::Due(Some(now)),
                        albums: Pending::Due(Some(now)),
                        selected: 0,
                    }));
                }
                Some(Entry::Album(album)) => {
                    let mut view = AlbumView::new(album.clone(), now);
                    view.cover = take_matching(&mut self.preview, view.album.cover.as_ref());
                    self.views.push(View::Album(view));
                }
                Some(Entry::Track(_)) | None => {}
            },
            (Focus::Field, KeyCode::Tab) => self.focus = Focus::Results,
            (Focus::Results, KeyCode::Tab | KeyCode::Char('/')) => self.focus = Focus::Field,
            (_, KeyCode::Down) | (Focus::Results, KeyCode::Char('j')) => self.select_next(now),
            (_, KeyCode::Up) | (Focus::Results, KeyCode::Char('k')) => self.select_previous(now),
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

    fn select_next(&mut self, now: Instant) {
        if self.selected + 1 < self.result_count() {
            self.selected += 1;
            self.moved_at = Some(now);
        }
    }

    fn select_previous(&mut self, now: Instant) {
        if self.selected > 0 {
            self.selected -= 1;
            self.moved_at = Some(now);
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

    /// The day's searches are used up: the pending query is sent at `until`
    /// instead, and the results say why they are not coming.
    pub fn search_capped(&mut self, until: Instant) {
        self.send_at = Some(until);
        self.results = Results::DailyLimitReached { until };
    }

    pub fn set_cap_problem(&mut self, problem: Option<String>) {
        self.cap_problem = problem;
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
                artists: Pending::Due(None),
                albums: Pending::Due(None),
            },
            Err(error) => Results::Failed(error.to_string()),
        };
    }

    /// The next request the popup waits on that is due now, if any.
    pub fn due_request(&self, now: Instant) -> Option<CatalogueRequest> {
        if let Results::Loaded {
            artists, albums, ..
        } = &self.results
        {
            let (search, query) = (self.latest, self.searched.clone());
            if artists.is_due(now) {
                return Some(CatalogueRequest::Artists { search, query });
            }
            if albums.is_due(now) {
                return Some(CatalogueRequest::Albums { search, query });
            }
        }
        if let Some(view) = self.artist_view() {
            if view.top_tracks.is_due(now) {
                return Some(CatalogueRequest::TopTracks(view.artist.id));
            }
            if view.albums.is_due(now) {
                return Some(CatalogueRequest::ArtistAlbums(view.artist.clone()));
            }
        }
        match self.views.last() {
            Some(View::Album(view)) if view.tracks.is_due(now) => {
                Some(CatalogueRequest::AlbumTracks(view.album.id))
            }
            _ => None,
        }
    }

    /// Records that `request` was sent.
    pub fn request_sent(&mut self, request: &CatalogueRequest) {
        if let Some(awaiting) = self.awaiting(request.awaited()) {
            awaiting.sent();
        }
    }

    /// Records that what `awaited` names must wait until `until` to be asked
    /// for, if it is still awaited.
    pub fn request_postponed(&mut self, awaited: Awaited, until: Instant) {
        if let Some(awaiting) = self.awaiting(awaited) {
            awaiting.postpone(until);
        }
    }

    /// Shows `answer` where it is awaited, if it still is.
    pub fn receive_answer(&mut self, answer: CatalogueAnswer) {
        match answer {
            CatalogueAnswer::Artists(search, result) => {
                if let Some(artists) = self.searched_artists(search) {
                    artists.receive(result);
                }
            }
            CatalogueAnswer::Albums(search, result) => {
                if let Some(albums) = self.searched_albums(search) {
                    albums.receive(result);
                }
            }
            CatalogueAnswer::TopTracks(artist_id, result) => {
                if let Some(view) = self.artist_view_of(artist_id) {
                    view.top_tracks.receive(result);
                }
            }
            CatalogueAnswer::ArtistAlbums(artist_id, result) => {
                if let Some(view) = self.artist_view_of(artist_id) {
                    view.albums.receive(result);
                }
            }
            CatalogueAnswer::AlbumTracks(album_id, result) => {
                if let Some(view) = self.album_view_of(album_id) {
                    view.tracks.receive(result);
                }
            }
        }
    }

    /// Whatever waits on what `awaited` names, if it still does.
    fn awaiting(&mut self, awaited: Awaited) -> Option<&mut dyn Awaiting> {
        Some(match awaited {
            Awaited::Artists(search) => self.searched_artists(search)?,
            Awaited::Albums(search) => self.searched_albums(search)?,
            Awaited::TopTracks(artist_id) => &mut self.artist_view_of(artist_id)?.top_tracks,
            Awaited::ArtistAlbums(artist_id) => &mut self.artist_view_of(artist_id)?.albums,
            Awaited::AlbumTracks(album_id) => &mut self.album_view_of(album_id)?.tracks,
        })
    }

    /// The Artists of search `search`, if it is the one shown.
    fn searched_artists(&mut self, search: SearchId) -> Option<&mut Pending<Vec<Artist>>> {
        match &mut self.results {
            Results::Loaded { artists, .. } if search == self.latest => Some(artists),
            _ => None,
        }
    }

    /// The Albums of search `search`, if it is the one shown.
    fn searched_albums(&mut self, search: SearchId) -> Option<&mut Pending<Vec<Album>>> {
        match &mut self.results {
            Results::Loaded { albums, .. } if search == self.latest => Some(albums),
            _ => None,
        }
    }

    /// The opened Artist, under an Album opened from it or not.
    fn artist_view(&self) -> Option<&ArtistView> {
        self.views.iter().find_map(|view| match view {
            View::Artist(view) => Some(view),
            View::Album(_) => None,
        })
    }

    /// The opened Artist, if it is Artist `artist_id`.
    fn artist_view_of(&mut self, artist_id: ArtistId) -> Option<&mut ArtistView> {
        self.views.iter_mut().find_map(|view| match view {
            View::Artist(view) if view.artist.id == artist_id => Some(view),
            View::Artist(_) | View::Album(_) => None,
        })
    }

    /// The opened Album on top of the views, if it is Album `album_id`.
    fn album_view_of(&mut self, album_id: AlbumId) -> Option<&mut AlbumView> {
        match self.views.last_mut()? {
            View::Album(view) if view.album.id == album_id => Some(view),
            View::Album(_) | View::Artist(_) => None,
        }
    }

    /// The Cover or Picture the preview panel is to show and has not asked
    /// for yet, recorded as asked for: the opened view's, or the selected
    /// result's, once the selection has rested on it. Only what can be seen
    /// is asked for, so that browsing does not flood Deezer with image
    /// requests.
    pub fn preview_cover_to_fetch(&mut self, now: Instant) -> Option<CoverId> {
        if !self.open || !self.preview_shown.get() {
            return None;
        }
        if let Some(view) = self.views.last_mut() {
            let (held, cover) = view.image_mut();
            return asked_for(held, cover);
        }
        if self
            .moved_at
            .is_some_and(|moved_at| now < moved_at + SELECTION_REST)
        {
            return None;
        }
        let wanted = self
            .selected_entry()
            .and_then(|entry| entry.cover().cloned());
        if self.preview.as_ref().map(Cover::id) == wanted.as_ref() {
            return None;
        }
        // The Cover of an earlier selection is let go of, still on its way
        // or not: when it arrives, nothing waits for it.
        self.preview = wanted.clone().map(Cover::loading);
        wanted
    }

    /// Hands Cover `id` to the previews waiting for it; `None` when it
    /// could not be had.
    pub fn preview_cover_arrived(
        &mut self,
        id: &CoverId,
        image: Option<&image::DynamicImage>,
        picker: &Picker,
    ) {
        let in_views = self
            .views
            .iter_mut()
            .filter_map(|view| view.image_mut().0.as_mut());
        for cover in in_views
            .chain(self.preview.as_mut())
            .filter(|cover| cover.id() == id)
        {
            cover.arrived(image.cloned(), picker);
        }
    }

    /// Dims Track `track_id` in the results and in the opened Album, now
    /// that it is known not to play.
    pub fn mark_unplayable(&mut self, track_id: TrackId) {
        let in_results = match &mut self.results {
            Results::Loaded { tracks, .. } => tracks.as_mut_slice(),
            _ => &mut [],
        };
        let in_views = self.views.iter_mut().flat_map(|view| {
            let tracks = match view {
                View::Artist(ArtistView {
                    top_tracks: Pending::Loaded(tracks),
                    ..
                })
                | View::Album(AlbumView {
                    tracks: Pending::Loaded(tracks),
                    ..
                }) => tracks.as_mut_slice(),
                _ => &mut [],
            };
            tracks.iter_mut()
        });
        for track in in_results
            .iter_mut()
            .chain(in_views)
            .filter(|track| track.id == track_id)
        {
            track.playable = false;
        }
    }

    fn next_id(&self) -> SearchId {
        SearchId(self.latest.0 + 1)
    }

    /// `accent` marks the selected result; `playing` is the Track now
    /// playing, marked wherever it is listed.
    pub fn render(
        &self,
        frame: &mut Frame,
        area: Rect,
        accent: Color,
        playing: Option<TrackId>,
        now: Instant,
    ) {
        let wide = area.width >= PREVIEW_MIN_WIDTH;
        self.preview_shown.set(wide);
        let opened = self.views.last();
        // Without the preview panel, the title row is all that is left to
        // say what was opened.
        let title = match opened.filter(|_| !wide) {
            Some(view) => format!(" {} Search · {} ", icons::SEARCH, view.card().name),
            None => format!(" {} Search ", icons::SEARCH),
        };
        let (popup, list_and_preview) = theme::render_popup(frame, area, title, accent);
        let (inner, preview) = if wide {
            let [list, _, preview] = Layout::horizontal([
                Constraint::Fill(1),
                Constraint::Length(2),
                Constraint::Percentage(PREVIEW_PERCENTAGE),
            ])
            .areas(list_and_preview);
            (list, Some(preview))
        } else {
            (list_and_preview, None)
        };
        if let Some(problem) = &self.cap_problem {
            frame.render_widget(
                Span::styled(format!(" {problem} "), theme::dimmed()),
                theme::bottom_row(popup),
            );
        }
        let rows = Rows::new(inner, accent, playing);
        if let Some(view) = opened {
            if let Some(preview) = preview {
                render_preview(frame, preview, view.image(), &view.card());
            }
            let since = now.saturating_duration_since(self.epoch);
            return match view {
                View::Artist(view) => view.render(frame, inner, rows, since),
                View::Album(view) => view.render(frame, inner, rows, since),
            };
        }
        if let (Some(preview), Some(entry)) = (preview, self.selected_entry()) {
            // Until the selection rests, the image of an earlier one may
            // still be held: the placeholder stands in rather than it.
            let cover = self
                .preview
                .as_ref()
                .filter(|cover| entry.cover() == Some(cover.id()));
            render_preview(frame, preview, cover, &entry.card());
        }

        let under_field = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ]);
        let [field, _, results] = under_field.areas(inner);
        self.render_field(frame, field, accent);
        match self.empty_state() {
            // Nothing is selected, so the preview panel is blank: the empty
            // state is centred across it too.
            Some(empty) => {
                let [_, _, results] = under_field.areas(list_and_preview);
                empty.render(frame, results, accent);
            }
            None => self.render_results(frame, results, rows, now),
        }
    }

    /// What the results show when there are none to list, before anything
    /// is typed or once a search matched nothing of any kind.
    fn empty_state(&self) -> Option<EmptyState> {
        match &self.results {
            Results::Idle => Some(EmptyState {
                icon: Some(icons::SEARCH),
                title: "Search Deezer".to_owned(),
                explanation: vec![Line::raw("Find Tracks, Artists and Albums by name")],
                hints: vec![
                    KeyHint {
                        key: "Enter",
                        action: "Play/Open",
                    },
                    KeyHint {
                        key: "Esc",
                        action: "Close",
                    },
                ],
            }),
            Results::Loaded {
                tracks,
                artists: Pending::Loaded(artists),
                albums: Pending::Loaded(albums),
            } if tracks.is_empty() && artists.is_empty() && albums.is_empty() => Some(EmptyState {
                icon: Some(icons::SEARCH),
                title: format!("No match for “{}”", self.searched),
                explanation: vec![Line::raw("Check the spelling or try fewer words")],
                hints: vec![KeyHint {
                    key: "Esc",
                    action: "Close",
                }],
            }),
            _ => None,
        }
    }

    fn render_field(&self, frame: &mut Frame, area: Rect, accent: Color) {
        let prompt = format!(" {} ", icons::SEARCH);
        let width = prompt.chars().count() + self.query.chars().count();
        frame.render_widget(
            Line::from(vec![
                Span::styled(prompt, theme::title(accent)),
                Span::raw(self.query.as_str()),
            ]),
            area,
        );
        let cursor_x = area
            .x
            .saturating_add(u16::try_from(width).unwrap_or(u16::MAX));
        frame.set_cursor_position(Position::new(cursor_x.min(area.right()), area.y));
    }

    fn render_results(&self, frame: &mut Frame, area: Rect, rows: Rows, now: Instant) {
        let since = now.saturating_duration_since(self.epoch);
        let lines = match &self.results {
            Results::Idle => Vec::new(),
            Results::Loading => {
                let list = SectionList::new(self.selected, rows, &self.searched, since);
                let (tracks, artists, albums) = (Pending::Sent, Pending::Sent, Pending::Sent);
                return render_sections(list, frame, area, &tracks, &artists, &albums);
            }
            Results::Loaded {
                tracks,
                artists,
                albums,
            } => {
                let list = SectionList::new(self.selected, rows, &self.searched, since);
                let tracks = Pending::Loaded(tracks.as_slice());
                return render_sections(list, frame, area, &tracks, artists, albums);
            }
            Results::Failed(message) => vec![failure(message.clone())],
            Results::Offline => vec![
                notice(
                    Some(icons::OFFLINE),
                    "Offline".to_owned(),
                    theme::title(theme::RED),
                ),
                notice(
                    None,
                    "Results will appear once Deezer is reachable again".to_owned(),
                    theme::dimmed(),
                ),
            ],
            Results::DailyLimitReached { until } => vec![
                notice(
                    Some(icons::WARNING),
                    "Daily search limit reached".to_owned(),
                    theme::title(theme::RED),
                ),
                notice(
                    None,
                    format!(
                        "Next search available in {}",
                        format_wait(until.saturating_duration_since(now))
                    ),
                    theme::dimmed(),
                ),
                notice(
                    None,
                    format!(
                        "At most {DAILY_SEARCHES} searches a day, so that Deezer does not block odn"
                    ),
                    theme::dimmed(),
                ),
            ],
        };
        frame.render_widget(Paragraph::new(lines), area);
    }
}

/// The Tracks, then the Artists, then the Albums, each under a heading.
fn render_sections(
    mut list: SectionList,
    frame: &mut Frame,
    area: Rect,
    tracks: &Pending<&[Track]>,
    artists: &Pending<Vec<Artist>>,
    albums: &Pending<Vec<Album>>,
) {
    list.section("Tracks", tracks, track_card);
    list.section("Artists", artists, artist_card);
    list.section("Albums", albums, album_card);
    list.render(frame, area);
}

/// Sections of two-line cards under headings, with one selection running
/// through all of them.
struct SectionList<'a> {
    lines: Vec<Line<'static>>,
    selected: usize,
    rows: Rows,
    /// Index of the first card of the next section.
    next_index: usize,
    /// The line after the selected card.
    selection_end: usize,
    searched: &'a str,
    /// Where the loading animations are in their cycle.
    since: Duration,
    /// The line where the first section's placeholders go, if it is still
    /// loading: as many as the height leaves once every section is laid out.
    fill_at: Option<usize>,
}

impl<'a> SectionList<'a> {
    fn new(selected: usize, rows: Rows, searched: &'a str, since: Duration) -> Self {
        Self {
            lines: Vec::new(),
            selected,
            rows,
            next_index: 0,
            selection_end: 0,
            searched,
            since,
            fill_at: None,
        }
    }

    fn section<T, L: AsRef<[T]>>(
        &mut self,
        name: &'static str,
        items: &Pending<L>,
        card: impl Fn(&T) -> Card,
    ) {
        let first = self.lines.is_empty();
        if !first {
            self.lines.push(Line::default());
        }
        let loading = matches!(items, Pending::Due(_) | Pending::Sent);
        let mut heading = heading(name);
        if loading {
            heading.push_span(Span::raw(" "));
            heading.push_span(Span::styled(
                spinner_frame(self.since),
                Style::new().fg(self.rows.accent),
            ));
        }
        self.lines.push(heading);
        match items {
            Pending::Due(_) | Pending::Sent if first => self.fill_at = Some(self.lines.len()),
            Pending::Due(_) | Pending::Sent => {
                for index in 0..PLACEHOLDERS {
                    let card = placeholder_card(index, self.rows.accent, self.since);
                    self.lines.extend(card);
                }
            }
            Pending::Loaded(items) if items.as_ref().is_empty() => {
                self.lines.push(empty_section(name, self.searched));
            }
            Pending::Loaded(items) => {
                for item in items.as_ref() {
                    let selected = self.next_index == self.selected;
                    self.lines.extend(self.rows.card(&card(item), selected));
                    if selected {
                        self.selection_end = self.lines.len();
                    }
                    self.next_index += 1;
                }
            }
            Pending::Failed(message) => self
                .lines
                .push(failure(format!("{name} could not be found. {message}"))),
        }
    }

    fn render(mut self, frame: &mut Frame, area: Rect) {
        if let Some(at) = self.fill_at {
            let room = usize::from(area.height).saturating_sub(self.lines.len());
            let count = (room / usize::from(CARD_HEIGHT)).max(1);
            let cards =
                (0..count).flat_map(|index| placeholder_card(index, self.rows.accent, self.since));
            let before = self.lines.len();
            self.lines.splice(at..at, cards);
            if self.selection_end > at {
                self.selection_end += self.lines.len() - before;
            }
        }
        frame.render_widget(scrolled_to(self.lines, self.selection_end, area), area);
    }
}

/// What an opened Artist or Album makes of a key.
enum ViewKey {
    /// Back to what it was opened from.
    Back,
    /// Opens this Album over it.
    Open(Album),
    Outcome(KeyOutcome),
}

impl ArtistView {
    /// What Enter does to the selected entry.
    fn enter_action(&self) -> &'static str {
        if self.selected < self.top_tracks.loaded().len() {
            "Play"
        } else {
            "Open"
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> ViewKey {
        let top_tracks = self.top_tracks.loaded();
        let albums = self.albums.loaded();
        match key.code {
            KeyCode::Esc => return ViewKey::Back,
            KeyCode::Enter => {
                if let Some(track) = top_tracks.get(self.selected) {
                    if track.playable {
                        return ViewKey::Outcome(KeyOutcome::PlayTopTracks {
                            artist_id: self.artist.id,
                            tracks: top_tracks.to_vec(),
                            start: self.selected,
                        });
                    }
                } else if let Some(album) = albums.get(self.selected - top_tracks.len()) {
                    return ViewKey::Open(album.clone());
                }
            }
            KeyCode::Char('s') => {
                if let Some(start) = top_tracks.iter().position(|track| track.playable) {
                    return ViewKey::Outcome(KeyOutcome::PlayTopTracks {
                        artist_id: self.artist.id,
                        tracks: top_tracks.to_vec(),
                        start,
                    });
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected + 1 < top_tracks.len() + albums.len() {
                    self.selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            _ => return ViewKey::Outcome(KeyOutcome::Ignored),
        }
        ViewKey::Outcome(KeyOutcome::Handled)
    }

    /// The Artist's Top Tracks, then their Albums.
    fn render(&self, frame: &mut Frame, list_area: Rect, rows: Rows, since: Duration) {
        let mut list = SectionList::new(self.selected, rows, &self.artist.name, since);
        list.section("Top Tracks", &self.top_tracks, track_card);
        list.section("Albums", &self.albums, album_card);
        list.render(frame, list_area);
    }
}

impl AlbumView {
    fn new(album: Album, now: Instant) -> Self {
        Self {
            album,
            cover: None,
            tracks: Pending::Due(Some(now)),
            selected: 0,
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> ViewKey {
        let tracks = self.tracks.loaded();
        match key.code {
            KeyCode::Esc => return ViewKey::Back,
            KeyCode::Enter
                if tracks
                    .get(self.selected)
                    .is_some_and(|track| track.playable) =>
            {
                return ViewKey::Outcome(KeyOutcome::PlayAlbum {
                    album_id: self.album.id,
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
            _ => return ViewKey::Outcome(KeyOutcome::Ignored),
        }
        ViewKey::Outcome(KeyOutcome::Handled)
    }

    /// The Album's Tracks in order.
    fn render(&self, frame: &mut Frame, list_area: Rect, rows: Rows, since: Duration) {
        // Numbered by their place on the Album, which a card cannot know.
        let cards = self.tracks.map(|tracks| {
            tracks
                .iter()
                .enumerate()
                .map(|(index, track)| album_track_card(index + 1, track))
                .collect::<Vec<_>>()
        });
        let mut list = SectionList::new(self.selected, rows, &self.album.title, since);
        list.section("Tracks", &cards, Card::clone);
        list.render(frame, list_area);
    }
}

/// Terminal width from which the search popup has room for the preview
/// panel beside its list; below it, the list keeps the whole width to stay
/// readable.
const PREVIEW_MIN_WIDTH: u16 = 110;
/// Share of the popup's width the preview panel takes.
const PREVIEW_PERCENTAGE: u16 = 35;
/// Rows kept under the image for the name and details.
const PREVIEW_TEXT_HEIGHT: u16 = 4;

/// The Cover, or its placeholder, then the name and details in full under
/// it.
fn render_preview(frame: &mut Frame, area: Rect, cover: Option<&Cover>, card: &Card) {
    // Terminal cells are about twice as tall as wide: this keeps it square.
    let side = (area.width / 2).min(area.height.saturating_sub(PREVIEW_TEXT_HEIGHT + 1));
    let [image, _, text] = Layout::vertical([
        Constraint::Length(side),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(area);
    let [image] = Layout::horizontal([Constraint::Length(side * 2)])
        .flex(Flex::Center)
        .areas(image);
    cover::render(frame, image, cover);
    let name_style = if card.playable {
        theme::bright_bold()
    } else {
        theme::dimmed()
    };
    let lines = vec![
        Line::styled(card.name.clone(), name_style),
        Line::styled(card.details.clone(), theme::dimmed()),
    ];
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).centered(),
        text,
    );
}

/// The Cover `preview` holds, taken out of it if it is Cover `id`, for
/// an opened entry to show without fetching it again.
fn take_matching(preview: &mut Option<Cover>, id: Option<&CoverId>) -> Option<Cover> {
    preview.take_if(|cover| Some(cover.id()) == id)
}

/// The id of `cover` to ask for, recorded in `held` as asked for, unless
/// it already was.
fn asked_for(held: &mut Option<Cover>, cover: Option<&CoverId>) -> Option<CoverId> {
    if held.is_some() {
        return None;
    }
    *held = cover.cloned().map(Cover::loading);
    cover.cloned()
}

/// `lines`, scrolled just enough for the line before `selection_end` to
/// show in `area`.
pub(super) fn scrolled_to(lines: Vec<Line<'_>>, selection_end: usize, area: Rect) -> Paragraph<'_> {
    let offset = selection_end.saturating_sub(usize::from(area.height));
    Paragraph::new(lines).scroll((u16::try_from(offset).unwrap_or(u16::MAX), 0))
}

fn heading(name: &'static str) -> Line<'static> {
    Line::styled(
        format!("{CARD_MARGIN}{}", name.to_lowercase()),
        theme::heading(),
    )
}

fn empty_section(kind: &str, searched: &str) -> Line<'static> {
    notice(
        None,
        format!("No {kind} match “{searched}”"),
        theme::dimmed(),
    )
}

/// The warning in red in the icon slot, the reason muted beside it.
pub(super) fn failure(message: String) -> Line<'static> {
    Line::from(vec![
        Span::raw(CARD_MARGIN),
        Span::styled(icons::WARNING, Style::new().fg(theme::RED)),
        Span::raw(" "),
        Span::styled(message, theme::dimmed()),
    ])
}

/// A line of a list that is not a card, aligned with the cards' names so
/// that it reads as part of the list; `icon` sits in their icon slot.
pub(super) fn notice(icon: Option<&'static str>, text: String, style: Style) -> Line<'static> {
    let icon = icon.unwrap_or(" ");
    Line::from(vec![
        Span::raw(CARD_MARGIN),
        Span::styled(icon, style),
        Span::raw(" "),
        Span::styled(text, style),
    ])
}

pub(super) const CARD_HEIGHT: u16 = 2;

/// What a card shows, before it is fitted to the width of its list.
#[derive(Clone)]
pub(super) struct Card {
    kind: Kind,
    name: String,
    /// Joined by `·`.
    details: String,
    playable: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Track(TrackId),
    Artist,
    Album,
    Favorites,
    Playlist,
}

/// How every list draws its cards, in the style of herdr's sidebar.
#[derive(Clone, Copy)]
pub(super) struct Rows {
    width: usize,
    /// Tints the selection and marks the Track now playing.
    accent: Color,
    playing: Option<TrackId>,
}

impl Rows {
    /// Cards as wide as `area`.
    pub(super) fn new(area: Rect, accent: Color, playing: Option<TrackId>) -> Self {
        Self {
            width: usize::from(area.width),
            accent,
            playing,
        }
    }

    /// The icon and the name, then the details under the name. The
    /// selected card is tinted across the whole width rather than marked,
    /// and each line is cut to fit so that the card keeps its two lines.
    pub(super) fn card(&self, card: &Card, selected: bool) -> [Line<'static>; 2] {
        let icon = match card.kind {
            Kind::Track(id) if self.playing == Some(id) => {
                Span::styled(icons::PLAYING, Style::new().fg(self.accent))
            }
            Kind::Track(_) => Span::styled(icons::TRACK, theme::dimmed()),
            Kind::Artist => Span::styled(icons::ARTIST, theme::dimmed()),
            Kind::Album => Span::styled(icons::ALBUM, theme::dimmed()),
            Kind::Favorites => Span::styled(icons::HEART, Style::new().fg(theme::RED)),
            Kind::Playlist => Span::styled(icons::PLAYLIST, theme::dimmed()),
        };
        let name_style = match (card.playable, selected) {
            (false, _) => theme::dimmed(),
            (true, true) => theme::bright_bold(),
            (true, false) => theme::soft(),
        };
        let room = self.width.saturating_sub(CARD_MARGIN.len() + 2);
        let lines = [
            Line::from(vec![
                Span::raw(CARD_MARGIN),
                icon,
                Span::raw(" "),
                Span::styled(truncate(&card.name, room), name_style),
            ]),
            Line::from(vec![
                Span::raw(CARD_MARGIN),
                Span::raw("  "),
                Span::styled(truncate(&card.details, room), theme::dimmed()),
            ]),
        ];
        let style = if selected {
            Style::new().bg(theme::selection(self.accent))
        } else {
            Style::new()
        };
        lines.map(|mut line| {
            let rest = self.width.saturating_sub(line.width());
            line.push_span(Span::raw(" ".repeat(rest)));
            line.style(style)
        })
    }
}

/// `text` cut to `width` cells, ending with `…` when it had to be cut.
fn truncate(text: &str, width: usize) -> String {
    if Span::raw(text).width() <= width {
        return text.to_owned();
    }
    let mut cut = String::new();
    for character in text.chars() {
        cut.push(character);
        if Span::raw(cut.as_str()).width() + 1 > width {
            cut.pop();
            break;
        }
    }
    cut.push('…');
    cut
}

/// The name, then the Artist, Album and duration.
pub(super) fn track_card(track: &Track) -> Card {
    let details = format!(
        "{} · {} · {}",
        track.artist,
        track.album,
        format_duration(track.duration)
    );
    Card {
        kind: Kind::Track(track.id),
        name: track.title.clone(),
        details,
        playable: track.playable,
    }
}

/// A Track within its Album: its number on the Album, and no Album name.
fn album_track_card(number: usize, track: &Track) -> Card {
    let details = format!("{} · {}", track.artist, format_duration(track.duration));
    Card {
        kind: Kind::Track(track.id),
        name: format!("{number}. {}", track.title),
        details,
        playable: track.playable,
    }
}

/// The Artist, then the Track count and year of release when they are known.
fn album_card(album: &Album) -> Card {
    let details = [
        Some(album.artist.clone()),
        album.track_count.map(|count| format!("{count} Tracks")),
        album.year.map(|year| year.to_string()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    Card {
        kind: Kind::Album,
        name: album.title.clone(),
        details,
        playable: true,
    }
}

/// The Favorites as an entry of the Library.
pub(super) fn favorites_card(details: String) -> Card {
    Card {
        kind: Kind::Favorites,
        name: "Favorites".to_owned(),
        details,
        playable: true,
    }
}

/// A Playlist as an entry of the Library.
pub(super) fn playlist_card(playlist: &Playlist) -> Card {
    Card {
        kind: Kind::Playlist,
        name: playlist.title.clone(),
        details: format!("{} Tracks", playlist.track_count),
        playable: true,
    }
}

fn artist_card(artist: &Artist) -> Card {
    Card {
        kind: Kind::Artist,
        name: artist.name.clone(),
        details: format!("{} Albums", artist.album_count),
        playable: true,
    }
}

pub(super) const CARD_MARGIN: &str = "  ";

/// Name and details widths of the placeholder cards, uneven so that they
/// read as text to come rather than as a bar.
const PLACEHOLDER_WIDTHS: [(usize, usize); 4] = [(24, 36), (18, 30), (28, 34), (16, 26)];

/// Placeholder cards of a loading section other than the first: enough to
/// show what is coming without pushing the sections below out of sight.
const PLACEHOLDERS: usize = 3;

/// Columns the shimmer sweeps: up to the end of the widest placeholder.
const SHIMMER_SPAN: usize = CARD_MARGIN.len() + 2 + widest_placeholder();
const SHIMMER_WIDTH: usize = 8;

const fn widest_placeholder() -> usize {
    let mut widest = 0;
    let mut index = 0;
    while index < PLACEHOLDER_WIDTHS.len() {
        let (name, details) = PLACEHOLDER_WIDTHS[index];
        if name > widest {
            widest = name;
        }
        if details > widest {
            widest = details;
        }
        index += 1;
    }
    widest
}
const SHIMMER_PERIOD: Duration = Duration::from_secs(1);

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SPINNER_FRAME: Duration = Duration::from_millis(80);

fn spinner_frame(since: Duration) -> &'static str {
    let frame = since.as_millis() / SPINNER_FRAME.as_millis();
    SPINNER[(frame % SPINNER.len() as u128) as usize]
}

/// The `index`th placeholder of a section: shaped like a card, with bars
/// where its icon, name and details will be, and the shimmer over them.
fn placeholder_card(index: usize, accent: Color, since: Duration) -> [Line<'static>; 2] {
    let (name, details) = PLACEHOLDER_WIDTHS[index % PLACEHOLDER_WIDTHS.len()];
    let phase = (since.as_secs_f32() / SHIMMER_PERIOD.as_secs_f32()).fract();
    let band_start = phase * SHIMMER_SPAN as f32;
    let bar = |column: usize| {
        // Wraps around, so that some bar is always under the band.
        let into_band = (column as f32 - band_start).rem_euclid(SHIMMER_SPAN as f32);
        let tint = if into_band < SHIMMER_WIDTH as f32 {
            theme::shimmer(accent)
        } else {
            theme::placeholder(accent)
        };
        Span::styled(" ", Style::new().bg(tint))
    };
    let icon = CARD_MARGIN.len();
    let text = icon + 2;
    let line = |bars: &mut dyn Iterator<Item = usize>| {
        let mut spans = vec![Span::raw(CARD_MARGIN)];
        let mut column = icon;
        for at in bars {
            spans.push(Span::raw(" ".repeat(at - column)));
            spans.push(bar(at));
            column = at + 1;
        }
        Line::from(spans)
    };
    [
        line(&mut std::iter::once(icon).chain(text..text + name)),
        line(&mut (text..text + details)),
    ]
}

/// Whole minutes, rounded up so that the wait is never shorter than said.
fn format_wait(wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60).max(1);
    match minutes / 60 {
        0 => format!("{minutes} min"),
        hours => format!("{hours} h {:02} min", minutes % 60),
    }
}

fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
