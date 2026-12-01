use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph, Wrap};
use ratatui_image::picker::Picker;

mod account;
mod favorites;
mod listen_reports;
mod queue_state;

use account::{ARL_EXPIRED, Account};
use favorites::{Favorites, Toggle};
use listen_reports::ListenReports;
use queue_state::{QueueId, QueueState};

use super::cover::{self, Cover};
use super::library_popup::{LibraryAnswer, LibraryKey, LibraryPopup, LibraryRequest};
use super::playback_screen::{self, NowPlaying};
use super::queue_popup::QueuePopup;
use super::search_popup::{CatalogueAnswer, CatalogueRequest, KeyOutcome, SearchId, SearchPopup};
use super::sign_in_screen::{ArlSource, SignInScreen};
use super::visualizer::Visualizer;
use super::{footer, theme};
use crate::arl_store::ArlStore;
use crate::clock::Clock;
use crate::deezer::{
    self, Arl, ConfiguredKey, CoverId, Deezer, DownloadStop, FavoriteIds, KeyError, Listen,
    ListenContext, LoadError, LoadedTrack, MediaDownload, Quality, RateLimited, ReportError,
    Session, SignInError, Track, TrackId,
};
use crate::media_controls::{self, Command, MediaControls, Position, ShownTrack};
use crate::player::{PlayError, Player, Volume};
use crate::queue::Queue;
use crate::search_cap::{SearchCap, SearchTimesStore};
use crate::volume_store::VolumeStore;

/// Everything the application talks to outside itself. The binary wires the
/// real ones; the test harness swaps in fixtures.
pub struct Services {
    pub clock: Arc<dyn Clock>,
    pub deezer: Deezer,
    pub player: Player,
    /// Runs the requests to Deezer, so that the interface never waits on
    /// the network.
    pub runtime: tokio::runtime::Handle,
    pub arl_store: ArlStore,
    /// An ARL supplied for this launch only; used instead of the stored one.
    pub environment_arl: Option<Arl>,
    pub volume_store: VolumeStore,
    pub search_times_store: SearchTimesStore,
    /// Where the configuration file is, to point the Listener at it.
    pub config_path: PathBuf,
    /// How the terminal draws images: detected before the interface takes
    /// over the terminal.
    pub picker: Picker,
    pub media_controls: Box<dyn MediaControls>,
}

/// Work finished in the background, waiting to be applied to the
/// interface.
enum Completion {
    Search(SearchId, Result<Vec<Track>, deezer::Error>),
    Catalogue(CatalogueAnswer),
    SignIn(Result<Session, SignInError>),
    Renewal(Result<Session, SignInError>),
    TrackLoaded(LoadId, Result<LoadedTrack, LoadError>),
    /// The download of the rest of a Track's media stopped.
    DownloadStopped(LoadId, DownloadStop),
    /// Carries the Listen back when Deezer did not count it for a stale
    /// session.
    ListenReported(Option<Listen>),
    /// `None` when the Cover could not be fetched or decoded.
    Cover(CoverId, Option<image::DynamicImage>),
    Mix {
        queue: QueueId,
        seed: Track,
        tracks: Result<Vec<Track>, LoadError>,
    },
    Library(LibraryRequest, Result<LibraryAnswer, LoadError>),
    FavoriteIds(Result<FavoriteIds, LoadError>),
    FavoriteToggled(Toggle, Result<(), LoadError>),
}

/// Identifies one Track load, so that a load overtaken by a later Enter is
/// dropped when it finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LoadId(u64);

/// The Track last started, from its start until it ends.
struct Current {
    track: Track,
    context: ListenContext,
    /// Once the Track has started playing.
    listening: Option<Listening>,
    status: Status,
    /// When a Mix seeded by this Track may be asked for, if the Queue wants
    /// one; `None` once it has been. Asked once per Track, so that a Mix
    /// that brings nothing new is not asked for again and again.
    mix_due: Option<Instant>,
    /// The rest of its media, once it started arriving.
    download: Option<Download>,
}

/// The download of the rest of a Track's media, which carries on in the
/// background while the Track plays.
struct Download {
    load: LoadId,
    /// What is left to download and when to resume, once the network was
    /// lost.
    resume: Option<(Box<MediaDownload>, Instant)>,
}

/// A Track played before the current one, with where it was played from
/// for the Listen of its replay.
struct Played {
    track: Track,
    context: ListenContext,
}

/// What the Listen of a Track that started playing needs from its start.
struct Listening {
    /// The Track heard, which Deezer may serve in place of the one started.
    track_id: TrackId,
    since: SystemTime,
    quality: Quality,
}

/// The next Track, loaded while the current one plays so that it starts
/// without a wait. Held in memory only (ADR 0001).
struct Prefetch {
    track: Track,
    media: Prefetched,
    download: Option<Download>,
}

enum Prefetched {
    Loading {
        load: LoadId,
        send_at: Option<Instant>,
    },
    Loaded(Result<LoadedTrack, LoadError>),
}

enum Status {
    Loading {
        load: LoadId,
        /// When the load is due to be sent; `None` once it has been.
        send_at: Option<Instant>,
    },
    Playing,
    Failed(String),
}

/// Whether Deezer answered the last time it was asked.
#[derive(Debug, Clone, Copy)]
enum Connection {
    Online,
    /// Requests wait until `retry_at`; each retry that fails doubles
    /// `delay`, so that a long outage is not hammered with requests.
    Offline {
        retry_at: Instant,
        delay: Duration,
    },
}

/// How long the first retry after losing the network waits, and the
/// longest any retry waits.
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

/// How far one key press moves within the Track.
const SEEK_STEP: Duration = Duration::from_secs(5);
/// Once the current Track has played this long, "previous" restarts it
/// instead of stepping back, as in other players.
const RESTART_AFTER: Duration = Duration::from_secs(3);

enum Direction {
    Backward,
    Forward,
}

/// A short message about something the player did on its own, shown until
/// `until`.
struct Notice {
    text: String,
    until: Instant,
}

/// How long a notice stays on screen.
const NOTICE_DURATION: Duration = Duration::from_secs(5);

/// Unplayable Tracks skipped in a row before playback stops, so that a
/// Queue of nothing but unplayable Tracks is not skipped through forever.
const MAX_SKIPS_IN_A_ROW: usize = 3;

/// Below this, the playback screen cannot be laid out without overlapping.
const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;

pub struct App {
    services: Services,
    account: Account,
    search: SearchPopup,
    queue_popup: QueuePopup,
    library: LibraryPopup,
    visualizer: Visualizer,
    current: Option<Current>,
    queue: QueueState,
    prefetch: Option<Prefetch>,
    /// The Cover of the current Track, the only one held.
    cover: Option<Cover>,
    notice: Option<Notice>,
    /// Tracks that failed to play this session, dimmed wherever they are
    /// listed again.
    unplayable: HashSet<TrackId>,
    /// Unplayable Tracks met since a Track last started playing.
    unplayable_in_a_row: usize,
    /// The Tracks played before the current one, oldest first, whatever
    /// Queue they came from, for "previous" to step back through.
    played: Vec<Played>,
    last_load: LoadId,
    connection: Connection,
    listens: ListenReports,
    favorites: Favorites,
    /// Where background work hands its Completion back.
    completion_sender: Sender<Completion>,
    completions: Receiver<Completion>,
    in_flight_requests: usize,
    /// Why the volume could not be read or saved, for the Listener.
    volume_problem: Option<String>,
    search_cap: SearchCap,
    /// What the Media Controls were last shown.
    shown: Option<media_controls::State>,
    quit: bool,
}

impl App {
    pub fn new(mut services: Services) -> Self {
        let now = services.clock.now();
        let sign_in = match services.environment_arl.take() {
            Some(arl) => SignInScreen::checking(arl, ArlSource::Environment, now),
            None => match services.arl_store.load() {
                Ok(Some(arl)) => SignInScreen::checking(arl, ArlSource::Stored, now),
                Ok(None) => SignInScreen::new(),
                Err(error) => SignInScreen::with_problem(format!(
                    "Could not read the stored ARL in {}: {error}",
                    services.arl_store.path().display()
                )),
            },
        };
        let mut volume_problem = None;
        match services.volume_store.load() {
            Ok(Some(volume)) => services
                .player
                .set_volume(volume, now)
                .expect("nothing is playing yet, so there is nothing to fail"),
            Ok(None) => {}
            Err(error) => {
                volume_problem = Some(format!(
                    "could not read {}: {error}",
                    services.volume_store.path().display()
                ));
            }
        }
        let mut search = SearchPopup::new(services.clock.now());
        let search_cap = match services.search_times_store.load() {
            Ok(sent) => SearchCap::new(sent),
            // Searching stays possible; the Listener is told the count may
            // be off.
            Err(error) => {
                search.set_cap_problem(Some(format!(
                    "could not read {}: {error}",
                    services.search_times_store.path().display()
                )));
                SearchCap::new(Vec::new())
            }
        };
        let (completion_sender, completions) = channel();
        Self {
            services,
            account: Account::signed_out(sign_in),
            search,
            queue_popup: QueuePopup::new(),
            library: LibraryPopup::new(now),
            visualizer: Visualizer::new(),
            current: None,
            queue: QueueState::new(),
            prefetch: None,
            cover: None,
            notice: None,
            unplayable: HashSet::new(),
            unplayable_in_a_row: 0,
            played: Vec::new(),
            last_load: LoadId(0),
            connection: Connection::Online,
            listens: ListenReports::new(),
            favorites: Favorites::new(),
            completion_sender,
            completions,
            in_flight_requests: 0,
            volume_problem,
            search_cap,
            shown: None,
            quit: false,
        }
    }

    pub fn handle_event(&mut self, event: Event) {
        // Resizes need no handling: every frame is laid out from the
        // terminal's current size.
        let key = match event {
            Event::Key(key) => key,
            Event::Paste(text) => {
                if let Some(sign_in) = self.account.sign_in_screen_mut() {
                    sign_in.paste(&text);
                }
                return;
            }
            _ => return,
        };
        if key.kind != KeyEventKind::Press {
            return;
        }
        // Raw mode turns Ctrl+C into a key press instead of a signal, and
        // it must quit from anywhere, even while typing a search.
        if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
            self.quit();
            return;
        }
        if let Some(sign_in) = self.account.sign_in_screen_mut() {
            sign_in.handle_key(key, self.services.clock.now());
            return;
        }
        let now = self.services.clock.now();
        if self.search.is_open() {
            match self.search.handle_key(key, now) {
                KeyOutcome::Handled => return,
                KeyOutcome::Play(track) => {
                    let context = self.search_context();
                    self.start_queue(Queue::single(track.clone()), track, context, now);
                    return;
                }
                KeyOutcome::PlayAlbum {
                    album_id,
                    tracks,
                    start,
                } => {
                    let Some(track) = tracks.get(start).cloned() else {
                        return;
                    };
                    let context = ListenContext::Album { album_id };
                    self.start_queue(Queue::album(tracks, start), track, context, now);
                    return;
                }
                KeyOutcome::PlayTopTracks {
                    artist_id,
                    tracks,
                    start,
                } => {
                    let Some(track) = tracks.get(start).cloned() else {
                        return;
                    };
                    let context = ListenContext::TopTracks { artist_id };
                    self.start_queue(Queue::top_tracks(tracks, start), track, context, now);
                    return;
                }
                KeyOutcome::Ignored => {}
            }
        }
        if self.library.is_open() {
            match self.library.handle_key(key, now) {
                LibraryKey::Handled => return,
                LibraryKey::PlayFavorites {
                    playlist_id,
                    tracks,
                    start,
                } => {
                    let Some(track) = tracks.get(start).cloned() else {
                        return;
                    };
                    let context = ListenContext::Favorites { playlist_id };
                    self.start_queue(Queue::favorites(tracks, start), track, context, now);
                    return;
                }
                LibraryKey::PlayPlaylist {
                    playlist_id,
                    tracks,
                    start,
                } => {
                    let Some(track) = tracks.get(start).cloned() else {
                        return;
                    };
                    let context = ListenContext::Playlist { playlist_id };
                    self.start_queue(Queue::playlist(tracks, start), track, context, now);
                    return;
                }
                LibraryKey::Ignored => {}
            }
        }
        if self.queue_popup.is_open() {
            let upcoming = self
                .queue
                .queue()
                .map_or(0, |queue| queue.upcoming().count());
            if self.queue_popup.handle_key(key, upcoming) {
                return;
            }
        }
        // Shift is reported with the characters it types, such as `+`.
        if key.modifiers.difference(KeyModifiers::SHIFT).is_empty() {
            match key.code {
                KeyCode::Char('q') => self.quit(),
                KeyCode::Char('/') => {
                    self.queue_popup.close();
                    self.library.close();
                    self.search.open();
                }
                KeyCode::Char('b') => {
                    self.search.close();
                    self.queue_popup.close();
                    self.library.open(now);
                }
                KeyCode::Char(' ') => self.services.player.toggle_pause(now),
                KeyCode::Char('n') => self.play_next(now),
                KeyCode::Char('p') => self.previous(now),
                KeyCode::Char('u') => {
                    self.library.close();
                    self.queue_popup.open();
                }
                KeyCode::Char('f') => self.toggle_favorite(),
                KeyCode::Left | KeyCode::Char('h') => self.seek(Direction::Backward, now),
                KeyCode::Right | KeyCode::Char('l') => self.seek(Direction::Forward, now),
                KeyCode::Char('+') => {
                    self.set_volume(self.services.player.volume().louder(), now);
                }
                KeyCode::Char('-') => self.set_volume(self.services.player.volume().quieter(), now),
                _ => {}
            }
        }
    }

    /// Acts on the desktop's Media Controls as on the keys that do the same
    /// in the terminal.
    fn follow_media_commands(&mut self, now: Instant) {
        let commands = self.services.media_controls.take_commands();
        // The desktop only offers to control a Track it was shown, so a
        // command arriving with none is stale. Nothing plays before signing
        // in either.
        if self.current.is_none() || self.account.sign_in_screen_mut().is_some() {
            return;
        }
        for command in commands {
            let paused = self
                .services
                .player
                .progress(now)
                .map(|progress| progress.paused);
            match command {
                Command::PlayPause => self.services.player.toggle_pause(now),
                Command::Play if paused == Some(true) => self.services.player.toggle_pause(now),
                Command::Pause if paused == Some(false) => self.services.player.toggle_pause(now),
                Command::Play | Command::Pause => {}
                Command::Next => self.play_next(now),
                Command::Previous => self.previous(now),
            }
        }
    }

    /// Marks the current Track as a Favorite, or unmarks it, at once;
    /// Deezer is told in the background.
    fn toggle_favorite(&mut self) {
        if let Some(current) = &self.current {
            self.favorites.toggle(
                current.track.id,
                current.track.title.clone(),
                current.context.clone(),
            );
        }
    }

    fn search_context(&self) -> ListenContext {
        ListenContext::Search {
            query: self.search.searched().to_owned(),
        }
    }

    /// Plays `track`, then `queue`, in place of whatever was playing and
    /// queued.
    fn start_queue(&mut self, queue: Queue, track: Track, context: ListenContext, now: Instant) {
        self.queue.start(queue, context.clone());
        self.prefetch = None;
        self.start(track, context, now);
    }

    /// Moves on to the next Track of the Queue, if it has one, using its
    /// media when it has already been loaded.
    fn play_next(&mut self, now: Instant) {
        let Some((track, context)) = self.queue.advance() else {
            return;
        };
        match self.prefetch.take() {
            Some(prefetch) if prefetch.track.id == track.id => {
                self.services.player.stop(now);
                self.listen_ended(Some(track.id));
                self.leave_current();
                let (status, listening) = match prefetch.media {
                    Prefetched::Loading { load, send_at } => {
                        (Status::Loading { load, send_at }, None)
                    }
                    Prefetched::Loaded(loaded) => match self.play(loaded, now) {
                        Ok(played) => played,
                        Err(reason) => return self.skip(track, context, reason, now),
                    },
                };
                self.current = Some(Current {
                    track,
                    context,
                    listening,
                    status,
                    mix_due: Some(now),
                    download: prefetch.download,
                });
            }
            _ => self.start(track, context, now),
        }
    }

    /// Restarts the current Track once it has played for a while, or when
    /// nothing comes before it; otherwise steps back to the Track before it,
    /// keeping the current one up next. The Track before is the preceding
    /// one of the Queue's source when it has an order of its own, played or
    /// not, else the one played before.
    fn previous(&mut self, now: Instant) {
        let elapsed = self
            .current
            .as_ref()
            .filter(|current| matches!(current.status, Status::Playing))
            .and_then(|_| self.services.player.progress(now))
            .map(|progress| progress.elapsed);
        if !elapsed.is_some_and(|elapsed| elapsed > RESTART_AFTER)
            && let Some(current) = &self.current
            && let Some(preceding) = self
                .queue
                .queue()
                .and_then(|queue| queue.preceding(current.track.id))
        {
            let (track, context) = (preceding.clone(), current.context.clone());
            if self
                .played
                .last()
                .is_some_and(|played| played.track.id == track.id)
            {
                self.played.pop();
            }
            self.step_back(track, context, now);
            return;
        }
        if elapsed.is_some_and(|elapsed| elapsed > RESTART_AFTER) || self.played.is_empty() {
            if elapsed.is_some() {
                self.jump_to(Duration::ZERO, now);
            }
            return;
        }
        let Some(Played { track, context }) = self.played.pop() else {
            return;
        };
        self.step_back(track, context, now);
    }

    /// Plays `track` in place of the current Track, which comes next.
    fn step_back(&mut self, track: Track, context: ListenContext, now: Instant) {
        self.services.player.stop(now);
        self.listen_ended(Some(track.id));
        if let (Some(current), Some(queue)) = (self.current.take(), self.queue.queue_mut()) {
            queue.put_back(current.track);
        }
        self.start(track, context, now);
    }

    fn seek(&mut self, direction: Direction, now: Instant) {
        let Some(progress) = self.services.player.progress(now) else {
            return;
        };
        let target = match direction {
            Direction::Backward => progress.elapsed.saturating_sub(SEEK_STEP),
            Direction::Forward => progress.elapsed + SEEK_STEP,
        };
        self.jump_to(target, now);
    }

    /// Moves within the current Track. The Media Controls are told, since
    /// they cannot tell a jump from playing on.
    fn jump_to(&mut self, target: Duration, now: Instant) {
        let result = self.services.player.seek(target, now);
        self.playback_failed(result, now);
        if let Some(progress) = self.services.player.progress(now) {
            self.services.media_controls.seeked(Position {
                elapsed: progress.elapsed,
                at: now,
            });
        }
    }

    fn set_volume(&mut self, volume: Volume, now: Instant) {
        let result = self.services.player.set_volume(volume, now);
        self.playback_failed(result, now);
        self.volume_problem = self.services.volume_store.save(volume).err().map(|error| {
            format!(
                "not remembered in {}: {error}",
                self.services.volume_store.path().display()
            )
        });
    }

    /// Deals with playback having stopped, if it did.
    fn playback_failed(&mut self, result: Result<(), PlayError>, now: Instant) {
        if let Err(error) = result {
            self.playback_stopped(error, now);
        }
    }

    /// Media that stops decoding partway is this Track's fault, so it is
    /// skipped like any unplayable Track; an output failure stops it all.
    fn playback_stopped(&mut self, error: PlayError, now: Instant) {
        match error {
            PlayError::Undecodable(reason) => {
                let next = self.queue.queue().and_then(Queue::next).map(|next| next.id);
                self.listen_ended(next);
                if let Some(current) = self.current.take() {
                    self.skip(current.track, current.context, undecodable(&reason), now);
                }
            }
            PlayError::Output(_) => {
                if let Some(current) = &mut self.current {
                    current.status = Status::Failed(play_failure(&error));
                }
                self.listen_ended(None);
            }
        }
    }

    /// Stops what was playing and loads `track` in its place.
    fn start(&mut self, track: Track, context: ListenContext, now: Instant) {
        self.services.player.stop(now);
        self.listen_ended(Some(track.id));
        self.leave_current();
        self.current = Some(Current {
            track,
            context,
            listening: None,
            status: Status::Loading {
                load: self.new_load(),
                send_at: Some(now),
            },
            mix_due: Some(now),
            download: None,
        });
    }

    /// Lets go of the current Track, remembering it if it was played.
    fn leave_current(&mut self) {
        if let Some(Current {
            track,
            context,
            status: Status::Playing,
            ..
        }) = self.current.take()
        {
            self.played.push(Played { track, context });
        }
    }

    fn new_load(&mut self) -> LoadId {
        self.last_load = LoadId(self.last_load.0 + 1);
        self.last_load
    }

    /// Applies the background work that has finished and starts the work
    /// that has become due. Called on every frame.
    pub fn update(&mut self) {
        while let Ok(completion) = self.completions.try_recv() {
            self.in_flight_requests -= 1;
            match completion {
                Completion::Search(search, result) => self.search_finished(search, result),
                Completion::Catalogue(answer) => self.catalogue_answered(answer),
                Completion::SignIn(verdict) => self.sign_in_finished(verdict),
                Completion::Renewal(verdict) => self.renewal_finished(verdict),
                Completion::TrackLoaded(load, loaded) => self.track_loaded(load, loaded),
                Completion::DownloadStopped(load, stop) => self.download_stopped(load, stop),
                Completion::ListenReported(refused) => self.listen_reported(refused),
                Completion::Cover(id, image) => self.cover_arrived(&id, image),
                Completion::Mix {
                    queue,
                    seed,
                    tracks,
                } => self.mix_arrived(queue, seed, tracks),
                Completion::Library(request, answer) => self.library_answered(&request, answer),
                Completion::FavoriteIds(ids) => self.favorite_ids_arrived(ids),
                Completion::FavoriteToggled(toggle, told) => self.favorite_toggled(toggle, told),
            }
        }
        let now = self.services.clock.now();
        self.follow_media_commands(now);
        self.start_due_sign_in(now);
        self.start_due_renewal(now);
        self.start_due_load(now);
        self.start_due_downloads(now);
        self.follow_playback(now);
        self.start_due_mix_retry(now);
        self.start_due_mix(now);
        self.start_due_prefetch(now);
        self.start_due_listens(now);
        self.start_due_favorites(now);
        self.follow_cover();
        self.start_due_preview_cover(now);
        self.start_due_search(now);
        self.start_due_catalogue_requests(now);
        self.start_due_library_requests(now);
        self.show_on_media_controls(now);
    }

    fn show_on_media_controls(&mut self, now: Instant) {
        let progress = self.services.player.progress(now);
        let status = match progress {
            None => media_controls::Status::Stopped,
            Some(progress) if progress.paused => media_controls::Status::Paused,
            Some(_) => media_controls::Status::Playing,
        };
        let state = media_controls::State {
            track: self.current.as_ref().map(|current| ShownTrack {
                id: current.track.id,
                title: current.track.title.clone(),
                artist: current.track.artist.clone(),
                album: current.track.album.clone(),
                duration: current.track.duration,
                cover_url: current
                    .track
                    .cover
                    .as_ref()
                    .map(|cover| self.services.deezer.cover_url(cover)),
            }),
            status,
        };
        if self.shown.as_ref() == Some(&state) {
            return;
        }
        let position = Position {
            elapsed: progress.map_or(Duration::ZERO, |progress| progress.elapsed),
            at: now,
        };
        self.services.media_controls.show(&state, position);
        self.shown = Some(state);
    }

    fn start_due_search(&mut self, now: Instant) {
        let Some(query) = self.search.due_search(now) else {
            return;
        };
        if let Some(retry_at) = self.offline_until(now) {
            self.search.search_offline(retry_at);
            return;
        }
        let wall_time = self.services.clock.system_time();
        if let Err(wait) = self.search_cap.check(wall_time) {
            self.search.search_capped(now + wait);
            return;
        }
        match self.services.deezer.search_tracks(query) {
            Ok(request) => {
                self.search_cap.record(wall_time);
                self.save_search_times();
                let search = self.search.search_sent();
                self.spawn(async move { Completion::Search(search, request.await) });
            }
            Err(limited) => self.search.search_postponed(now + limited.retry_after),
        }
    }

    fn save_search_times(&mut self) {
        let problem = self
            .services
            .search_times_store
            .save(self.search_cap.sent())
            .err()
            .map(|error| {
                format!(
                    "could not save {}: {error}",
                    self.services.search_times_store.path().display()
                )
            });
        self.search.set_cap_problem(problem);
    }

    /// Sends what the search popup waits on besides the Tracks of a search.
    fn start_due_catalogue_requests(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        while let Some(request) = self.search.due_request(now) {
            match catalogue_request(&self.services.deezer, offline_until, now, &request) {
                Ok(work) => {
                    self.search.request_sent(&request);
                    self.spawn(work);
                }
                Err(retry_at) => self.search.request_postponed(request.awaited(), retry_at),
            }
        }
    }

    fn catalogue_answered(&mut self, answer: CatalogueAnswer) {
        // The Artists and Albums of a search wait for the network as its
        // Tracks do; what an opened Artist or Album lists does not.
        if matches!(
            answer,
            CatalogueAnswer::Artists(..) | CatalogueAnswer::Albums(..)
        ) {
            if let Some(deezer::Error::Unreachable(_)) = answer.error() {
                let retry_at = self.network_lost(self.services.clock.now());
                self.search.request_postponed(answer.awaited(), retry_at);
                return;
            }
            self.connection = Connection::Online;
        }
        let answer = match answer {
            CatalogueAnswer::TopTracks(artist_id, result) => CatalogueAnswer::TopTracks(
                artist_id,
                result.map(|tracks| self.known_unplayable(tracks)),
            ),
            answer => answer,
        };
        self.search.receive_answer(answer);
    }

    /// Sends what the Library popup waits on.
    fn start_due_library_requests(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        while let Some(request) = self.library.due_request(now) {
            let Some(session) = self.account.session() else {
                return;
            };
            match library_request(&self.services.deezer, session, offline_until, now, &request) {
                Ok(work) => {
                    self.library.request_sent(&request);
                    self.spawn(work);
                }
                Err(retry_at) => self.library.request_postponed(&request, retry_at),
            }
        }
    }

    fn library_answered(
        &mut self,
        request: &LibraryRequest,
        answer: Result<LibraryAnswer, LoadError>,
    ) {
        let now = self.services.clock.now();
        let answer = match answer {
            Err(LoadError::SessionExpired) => {
                // Asked for again once there is a session Deezer accepts.
                self.library.request_postponed(request, now);
                self.session_expired(now);
                return;
            }
            Err(LoadError::Failed(deezer::Error::Unreachable(_))) => {
                let retry_at = self.network_lost(now);
                self.library.request_postponed(request, retry_at);
                return;
            }
            Ok(LibraryAnswer::Tracks(tracks)) => {
                Ok(LibraryAnswer::Tracks(self.known_unplayable(tracks)))
            }
            Ok(answer) => Ok(answer),
            Err(error) => Err(failure(error)),
        };
        self.connection = Connection::Online;
        self.library.receive(request, answer, now);
    }

    /// Fetches the Cover of the current Track unless it is the one held, and
    /// lets go of the one held once the current Track no longer names it.
    fn follow_cover(&mut self) {
        let wanted = self
            .current
            .as_ref()
            .and_then(|current| current.track.cover.clone());
        if self.cover.as_ref().map(Cover::id) == wanted.as_ref() {
            return;
        }
        self.cover = None;
        let Some(id) = wanted else {
            return;
        };
        let request = self.services.deezer.cover(&id);
        self.cover = Some(Cover::loading(id.clone()));
        self.spawn(async move {
            // Why a Cover is missing is of no use to the Listener: the
            // placeholder stands in for it and playback goes on regardless.
            let image = request
                .await
                .ok()
                .and_then(|bytes| image::load_from_memory(&bytes).ok());
            Completion::Cover(id, image)
        });
    }

    fn cover_arrived(&mut self, id: &CoverId, image: Option<image::DynamicImage>) {
        self.search
            .preview_cover_arrived(id, image.as_ref(), &self.services.picker);
        if let Some(cover) = self.cover.as_mut().filter(|cover| cover.id() == id) {
            cover.arrived(image, &self.services.picker);
        }
    }

    /// Fetches the Cover or Picture the search popup's preview is to show,
    /// if one is due. Like the playing Track's Cover, it is not
    /// rate-limited.
    fn start_due_preview_cover(&mut self, now: Instant) {
        let Some(id) = self.search.preview_cover_to_fetch(now) else {
            return;
        };
        let request = self.services.deezer.cover(&id);
        self.spawn(async move {
            let image = request
                .await
                .ok()
                .and_then(|bytes| image::load_from_memory(&bytes).ok());
            Completion::Cover(id, image)
        });
    }

    fn search_finished(&mut self, search: SearchId, result: Result<Vec<Track>, deezer::Error>) {
        if let Err(deezer::Error::Unreachable(_)) = result {
            let retry_at = self.network_lost(self.services.clock.now());
            if self.search.is_latest(search) {
                self.search.search_offline(retry_at);
            }
        } else {
            self.connection = Connection::Online;
            let result = result.map(|tracks| self.known_unplayable(tracks));
            self.search.receive(search, result);
        }
    }

    /// Records that Deezer could not be reached, and returns when to try
    /// again. The requests that fail together share one retry.
    fn network_lost(&mut self, now: Instant) -> Instant {
        let (retry_at, delay) = match self.connection {
            Connection::Offline { retry_at, delay } if retry_at > now => (retry_at, delay),
            Connection::Offline { delay, .. } => {
                let delay = (delay * 2).min(MAX_RETRY_DELAY);
                (now + delay, delay)
            }
            Connection::Online => (now + FIRST_RETRY_DELAY, FIRST_RETRY_DELAY),
        };
        self.connection = Connection::Offline { retry_at, delay };
        retry_at
    }

    /// When requests may be sent again, if they must wait for a retry.
    fn offline_until(&self, now: Instant) -> Option<Instant> {
        match self.connection {
            Connection::Offline { retry_at, .. } if retry_at > now => Some(retry_at),
            _ => None,
        }
    }

    fn start_due_sign_in(&mut self, now: Instant) {
        let Some(sign_in) = self.account.sign_in_screen_mut() else {
            return;
        };
        let Some(arl) = sign_in.due_check(now) else {
            return;
        };
        match self.services.deezer.sign_in(arl) {
            Ok(request) => {
                sign_in.check_sent();
                self.spawn(async move { Completion::SignIn(request.await) });
            }
            Err(limited) => sign_in.check_postponed(now + limited.retry_after),
        }
    }

    /// Deezer refused the session: checks the ARL again before anything
    /// else is sent.
    fn session_expired(&mut self, now: Instant) {
        // Deezer answered, so it is reachable: an expired session is never
        // taken for a lost network.
        self.connection = Connection::Online;
        self.account.session_expired(now);
    }

    fn start_due_renewal(&mut self, now: Instant) {
        let Some(session) = self.account.due_renewal(now) else {
            return;
        };
        match self.services.deezer.renew(session) {
            Ok(request) => {
                self.account.renewal_sent(now);
                self.spawn(async move { Completion::Renewal(request.await) });
            }
            Err(limited) => self.account.renewal_postponed(now + limited.retry_after),
        }
    }

    fn renewal_finished(&mut self, verdict: Result<Session, SignInError>) {
        if !self.account.is_renewing() {
            return;
        }
        let now = self.services.clock.now();
        if let Err(SignInError::Failed(deezer::Error::Unreachable(_))) = verdict {
            self.network_lost(now);
        } else {
            self.connection = Connection::Online;
        }
        self.account.renewal_finished(verdict, now);
    }

    fn start_due_load(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        let Some(session) = self.account.session() else {
            return;
        };
        let Some(Current {
            track,
            status: Status::Loading { load, send_at },
            ..
        }) = &mut self.current
        else {
            return;
        };
        if !send_at.is_some_and(|due| due <= now) {
            return;
        }
        let load = *load;
        match send_due(offline_until, now, || {
            self.services.deezer.load_track(session, track.id)
        }) {
            Ok(request) => {
                *send_at = None;
                self.spawn(async move { Completion::TrackLoaded(load, request.await) });
            }
            Err(retry_at) => *send_at = Some(retry_at),
        }
    }

    fn track_loaded(&mut self, load: LoadId, mut loaded: Result<LoadedTrack, LoadError>) {
        let now = self.services.clock.now();
        if matches!(loaded, Err(LoadError::SessionExpired)) {
            // Sent again once there is a session Deezer accepts.
            if let Some(send_at) = self.load_send_at(load) {
                *send_at = Some(now);
            }
            self.session_expired(now);
            return;
        }
        let is_prefetch = self.prefetch.as_ref().is_some_and(|prefetch| {
            matches!(prefetch.media, Prefetched::Loading { load: loading, .. } if loading == load)
        });
        if is_prefetch {
            let media = if let Err(LoadError::Failed(deezer::Error::Unreachable(_))) = loaded {
                Prefetched::Loading {
                    load,
                    send_at: Some(self.network_lost(now)),
                }
            } else {
                self.connection = Connection::Online;
                let download = self.carry_on_download(load, &mut loaded);
                if let Some(prefetch) = &mut self.prefetch {
                    prefetch.download = download;
                }
                Prefetched::Loaded(loaded)
            };
            if let Some(prefetch) = &mut self.prefetch {
                prefetch.media = media;
            }
            return;
        }
        let is_current = self.current.as_ref().is_some_and(|current| {
            matches!(current.status, Status::Loading { load: loading, .. } if loading == load)
        });
        if !is_current {
            return;
        }
        if let Err(LoadError::Failed(deezer::Error::Unreachable(_))) = loaded {
            // The Track stays the one to play, and is loaded again once the
            // network is back.
            let send_at = Some(self.network_lost(now));
            if let Some(current) = &mut self.current {
                current.status = Status::Loading { load, send_at };
                current.listening = None;
            }
            return;
        }
        self.connection = Connection::Online;
        let download = self.carry_on_download(load, &mut loaded);
        match self.play(loaded, now) {
            Ok((status, listening)) => {
                if let Some(current) = &mut self.current {
                    current.status = status;
                    current.listening = listening;
                    current.download = download;
                }
            }
            Err(reason) => {
                if let Some(current) = self.current.take() {
                    self.skip(current.track, current.context, reason, now);
                }
            }
        }
    }

    /// Downloads the rest of the media `loaded` holds, if any is left, in
    /// the background.
    fn carry_on_download(
        &mut self,
        load: LoadId,
        loaded: &mut Result<LoadedTrack, LoadError>,
    ) -> Option<Download> {
        let rest = loaded.as_mut().ok()?.rest.take()?;
        self.spawn(async move { Completion::DownloadStopped(load, rest.finish().await) });
        Some(Download { load, resume: None })
    }

    fn download_stopped(&mut self, load: LoadId, stop: DownloadStop) {
        let DownloadStop::NetworkLost(rest) = stop else {
            return;
        };
        let resume_at = self.network_lost(self.services.clock.now());
        if let Some(download) = self.downloads().find(|download| download.load == load) {
            download.resume = Some((rest, resume_at));
        }
    }

    /// Resumes the downloads the network cut, once it may be back. Like
    /// Covers, they are not rate-limited: they go to a CDN.
    fn start_due_downloads(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        let mut due = Vec::new();
        for download in self.downloads() {
            let Some((rest, resume_at)) = download.resume.take() else {
                continue;
            };
            match offline_until {
                _ if resume_at > now => download.resume = Some((rest, resume_at)),
                Some(retry_at) => download.resume = Some((rest, retry_at)),
                None => due.push((download.load, rest)),
            }
        }
        for (load, rest) in due {
            self.spawn(async move { Completion::DownloadStopped(load, rest.finish().await) });
        }
    }

    /// The downloads of the current Track and of the next one.
    fn downloads(&mut self) -> impl Iterator<Item = &mut Download> {
        [
            self.current
                .as_mut()
                .and_then(|current| current.download.as_mut()),
            self.prefetch
                .as_mut()
                .and_then(|prefetch| prefetch.download.as_mut()),
        ]
        .into_iter()
        .flatten()
    }

    /// When load `load` is due to be sent, if it is still wanted.
    fn load_send_at(&mut self, load: LoadId) -> Option<&mut Option<Instant>> {
        if let Some(Prefetch {
            media:
                Prefetched::Loading {
                    load: loading,
                    send_at,
                },
            ..
        }) = &mut self.prefetch
            && *loading == load
        {
            return Some(send_at);
        }
        match &mut self.current {
            Some(Current {
                status:
                    Status::Loading {
                        load: loading,
                        send_at,
                    },
                ..
            }) if *loading == load => Some(send_at),
            _ => None,
        }
    }

    /// Hands the media to the player, and says how the Track's Listen
    /// starts if it started playing. Fails with the reason when this Track
    /// cannot be played at all, so that it can be skipped.
    fn play(
        &mut self,
        loaded: Result<LoadedTrack, LoadError>,
        now: Instant,
    ) -> Result<(Status, Option<Listening>), String> {
        Ok(match loaded {
            Ok(LoadedTrack {
                track_id,
                media,
                quality,
                ..
            }) => match self.services.player.play(media, now) {
                Err(PlayError::Undecodable(reason)) => return Err(undecodable(&reason)),
                Ok(()) => {
                    self.unplayable_in_a_row = 0;
                    (
                        Status::Playing,
                        Some(Listening {
                            track_id,
                            since: self.services.clock.system_time(),
                            quality,
                        }),
                    )
                }
                Err(error) => (Status::Failed(play_failure(&error)), None),
            },
            Err(LoadError::Unavailable(reason)) => return Err(reason),
            Err(LoadError::Malformed(what)) => return Err(deezer_changed_for_track(&what)),
            Err(error) => (
                Status::Failed(load_failure(error, &self.services.config_path)),
                None,
            ),
        })
    }

    /// Moves past `track`, which cannot be played, to the next Track of the
    /// Queue, saying so. With nothing to move on to, or after too many in a
    /// row, `track` stays on screen with the reason.
    fn skip(&mut self, track: Track, context: ListenContext, reason: String, now: Instant) {
        self.unplayable.insert(track.id);
        self.search.mark_unplayable(track.id);
        self.unplayable_in_a_row += 1;
        let stop = if self.unplayable_in_a_row >= MAX_SKIPS_IN_A_ROW {
            Some(format!(
                "{} Tracks in a row could not be played, so playback stopped. This one: {reason}",
                self.unplayable_in_a_row
            ))
        } else if self.queue.next().is_none() {
            Some(load_failure(
                LoadError::Unavailable(reason),
                &self.services.config_path,
            ))
        } else {
            None
        };
        if let Some(message) = stop {
            self.unplayable_in_a_row = 0;
            self.current = Some(Current {
                track,
                context,
                listening: None,
                status: Status::Failed(message),
                mix_due: None,
                download: None,
            });
            return;
        }
        self.notice = Some(Notice {
            text: format!(
                "Skipped “{}” · {}: it cannot be played",
                track.title, track.artist
            ),
            until: now + NOTICE_DURATION,
        });
        self.current = None;
        self.play_next(now);
    }

    /// Asks for a Mix seeded by the Track playing, once the Queue wants one.
    fn start_due_mix(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        let Some(session) = self.account.session() else {
            return;
        };
        if self.queue.is_retrying_mix() {
            return;
        }
        let (Some(current), Some(queue)) = (&mut self.current, self.queue.queue()) else {
            return;
        };
        if !matches!(current.status, Status::Playing)
            || !current.mix_due.is_some_and(|due| due <= now)
            || !queue.wants_mix()
        {
            return;
        }
        match send_due(offline_until, now, || {
            self.services.deezer.mix(session, current.track.id)
        }) {
            Ok(request) => {
                current.mix_due = None;
                let queue = self.queue.id();
                let seed = current.track.clone();
                self.spawn(async move {
                    Completion::Mix {
                        queue,
                        seed,
                        tracks: request.await,
                    }
                });
            }
            Err(retry_at) => current.mix_due = Some(retry_at),
        }
    }

    /// Asks again for a Mix that could not be fetched for lack of network.
    fn start_due_mix_retry(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        let Some(session) = self.account.session() else {
            return;
        };
        let Some(seed_id) = self.queue.due_mix_retry(now) else {
            return;
        };
        match send_due(offline_until, now, || {
            self.services.deezer.mix(session, seed_id)
        }) {
            Ok(request) => {
                let Some((queue, seed)) = self.queue.mix_retry_sent() else {
                    return;
                };
                self.spawn(async move {
                    Completion::Mix {
                        queue,
                        seed,
                        tracks: request.await,
                    }
                });
            }
            Err(retry_at) => self.queue.mix_retry_postponed(retry_at),
        }
    }

    fn mix_arrived(&mut self, queue: QueueId, seed: Track, tracks: Result<Vec<Track>, LoadError>) {
        if matches!(tracks, Err(LoadError::SessionExpired)) && queue == self.queue.id() {
            let now = self.services.clock.now();
            // Asked for again once there is a session Deezer accepts.
            if let Some(current) = &mut self.current
                && current.track.id == seed.id
            {
                current.mix_due = Some(now);
            }
            self.session_expired(now);
            return;
        }
        if let Err(LoadError::Failed(deezer::Error::Unreachable(_))) = tracks {
            let send_at = self.network_lost(self.services.clock.now());
            self.queue.retry_mix(queue, seed, send_at);
            return;
        }
        self.connection = Connection::Online;
        // A Mix that could not be fetched is asked for again with the next
        // Track; until then the Queue plays what it has.
        if let Ok(tracks) = tracks {
            self.queue.add_mix(queue, seed, tracks);
        }
    }

    /// Loads the next Track while the current one plays.
    fn start_due_prefetch(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        if self.account.session().is_none()
            || !matches!(
                self.current,
                Some(Current {
                    status: Status::Playing,
                    ..
                })
            )
        {
            return;
        }
        let Some(next) = self.queue.next() else {
            return;
        };
        if self
            .prefetch
            .as_ref()
            .is_none_or(|prefetch| prefetch.track.id != next.id)
        {
            let track = next.clone();
            let load = self.new_load();
            self.prefetch = Some(Prefetch {
                track,
                media: Prefetched::Loading {
                    load,
                    send_at: Some(now),
                },
                download: None,
            });
        }
        let Some(Prefetch {
            track,
            media: Prefetched::Loading { load, send_at },
            ..
        }) = &mut self.prefetch
        else {
            return;
        };
        if !send_at.is_some_and(|due| due <= now) {
            return;
        }
        let Some(session) = self.account.session() else {
            return;
        };
        let load = *load;
        match send_due(offline_until, now, || {
            self.services.deezer.load_track(session, track.id)
        }) {
            Ok(request) => {
                *send_at = None;
                self.spawn(async move { Completion::TrackLoaded(load, request.await) });
            }
            Err(retry_at) => *send_at = Some(retry_at),
        }
    }

    /// Feeds the audio output, and moves on to the next Track once the
    /// current one has ended, or once the Queue has one after running out.
    fn follow_playback(&mut self, now: Instant) {
        if let Some(current) = &mut self.current
            && matches!(current.status, Status::Playing)
        {
            if let Err(error) = self.services.player.update(now) {
                self.playback_stopped(error, now);
            } else if self.services.player.progress(now).is_none() {
                let next = self.queue.queue().and_then(Queue::next).map(|next| next.id);
                self.listen_ended(next);
                self.leave_current();
            }
        }
        if self.account.is_expired() {
            // The Queue stays as it is, to carry on with its next Track once
            // the Listener has signed in again.
            let playing = matches!(
                self.current,
                Some(Current {
                    status: Status::Playing,
                    ..
                })
            );
            if !playing {
                self.account.sign_out_expired();
            }
            return;
        }
        if self.current.is_none() {
            self.play_next(now);
        }
    }

    /// Queues the Listen of the current Track if it has stopped playing,
    /// as the web player reports a Listen when its Track is over for it,
    /// naming the Track that takes over if one does.
    fn listen_ended(&mut self, next_track_id: Option<TrackId>) {
        let Some(heard) = self.services.player.take_heard() else {
            return;
        };
        let Some(Current {
            track,
            context,
            listening:
                Some(Listening {
                    track_id,
                    since,
                    quality,
                }),
            ..
        }) = &self.current
        else {
            return;
        };
        self.listens.push(Listen {
            track_id: *track_id,
            mix_payload: track.mix_payload.clone(),
            quality: *quality,
            context: context.clone(),
            started: *since,
            heard: heard.duration,
            pauses: heard.pauses,
            seeks: heard.seeks,
            next_track_id,
        });
    }

    /// Sends the pending Listens the rate limit allows; the others wait for
    /// their turn, since every Listen must reach Deezer (ADR 0002).
    fn start_due_listens(&mut self, now: Instant) {
        let Some(session) = self.account.session() else {
            return;
        };
        // A failed report is not retried, so Listens wait until another
        // request has found Deezer reachable again rather than serve as a
        // retry themselves.
        if matches!(self.connection, Connection::Offline { .. }) {
            return;
        }
        let mut requests = Vec::new();
        while let Some(listen) = self.listens.next_due(now) {
            match self.services.deezer.report_listen(session, &listen) {
                Ok(request) => requests.push((listen, request)),
                Err(limited) => {
                    self.listens.postpone(listen, now + limited.retry_after);
                    break;
                }
            }
        }
        for (listen, request) in requests {
            self.listens.sent();
            self.spawn(async move {
                // A failed report must not interrupt the music, and is not
                // retried: Deezer may have counted it even if its answer was
                // lost, and a Listen counted twice is as wrong as one missed.
                // Only a stale session is known to keep it from counting.
                let refused = match request.await {
                    Err(ReportError::SessionExpired) => Some(listen),
                    Ok(()) | Err(ReportError::Failed(_)) => None,
                };
                Completion::ListenReported(refused)
            });
        }
    }

    /// A Listen refused for a stale session goes first once the session is
    /// renewed.
    fn listen_reported(&mut self, refused: Option<Listen>) {
        let session_refused = refused.is_some();
        self.listens.reported(refused);
        if session_refused {
            self.session_expired(self.services.clock.now());
        }
    }

    /// Whether Listens are still on their way to Deezer, so that closing
    /// the player can wait for them.
    pub fn is_reporting_listens(&self) -> bool {
        self.listens.is_reporting()
    }

    fn sign_in_finished(&mut self, verdict: Result<Session, SignInError>) {
        let Some(sign_in) = self.account.sign_in_screen_mut() else {
            return;
        };
        let (verdict, session) = match verdict {
            Ok(session) => (Ok(()), Some(session)),
            Err(error) => (Err(error), None),
        };
        let Some(accepted) = sign_in.finish(verdict) else {
            return;
        };
        if accepted.source == ArlSource::Pasted
            && let Err(error) = self.services.arl_store.save(&accepted.arl)
        {
            *sign_in = SignInScreen::with_problem(format!(
                "Deezer accepted the ARL, but it could not be saved in {}: {error}",
                self.services.arl_store.path().display()
            ));
            return;
        }
        if let Some(session) = session {
            self.account.signed_in(session);
            self.favorites.load_at(self.services.clock.now());
        }
    }

    /// Reads the Favorites once signed in, and tells Deezer of the Tracks
    /// marked or unmarked since.
    fn start_due_favorites(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        let Some(session) = self.account.session() else {
            return;
        };
        if self.favorites.is_load_due(now) {
            match send_due(offline_until, now, || {
                self.services.deezer.favorite_ids(session)
            }) {
                Ok(request) => {
                    self.favorites.load_sent();
                    self.spawn(async move { Completion::FavoriteIds(request.await) });
                }
                Err(retry_at) => self.favorites.load_at(retry_at),
            }
        }
        let Some(session) = self.account.session() else {
            return;
        };
        let Some(toggle) = self.favorites.next_due(now) else {
            return;
        };
        let deezer = &self.services.deezer;
        match send_due(offline_until, now, || {
            if toggle.favorite {
                deezer
                    .add_favorite(session, toggle.track_id, &toggle.context)
                    .map(|request| Box::pin(request) as FavoriteRequest)
            } else {
                deezer
                    .remove_favorite(session, toggle.track_id, &toggle.context)
                    .map(|request| Box::pin(request) as FavoriteRequest)
            }
        }) {
            Ok(request) => {
                self.favorites.sent();
                self.spawn(async move { Completion::FavoriteToggled(toggle, request.await) });
            }
            Err(retry_at) => self.favorites.postpone(toggle, Some(retry_at)),
        }
    }

    fn favorite_ids_arrived(&mut self, ids: Result<FavoriteIds, LoadError>) {
        let now = self.services.clock.now();
        match ids {
            Err(LoadError::SessionExpired) => {
                // Read again once there is a session Deezer accepts.
                self.favorites.load_at(now);
                self.session_expired(now);
            }
            Err(LoadError::Failed(deezer::Error::Unreachable(_))) => {
                let retry_at = self.network_lost(now);
                self.favorites.load_at(retry_at);
            }
            Err(error) => {
                self.connection = Connection::Online;
                self.notice = Some(Notice {
                    text: format!("Your Favorites could not be read: {}", failure(error)),
                    until: now + NOTICE_DURATION,
                });
            }
            Ok(ids) => {
                self.connection = Connection::Online;
                self.favorites.loaded(ids.ids().collect());
            }
        }
    }

    fn favorite_toggled(&mut self, toggle: Toggle, told: Result<(), LoadError>) {
        let now = self.services.clock.now();
        let error = match told {
            Ok(()) => {
                self.connection = Connection::Online;
                self.favorites.told();
                return;
            }
            Err(LoadError::SessionExpired) => {
                // Sent again once there is a session Deezer accepts.
                self.favorites.postpone(toggle, None);
                self.session_expired(now);
                return;
            }
            Err(LoadError::Failed(deezer::Error::Unreachable(error))) => {
                self.network_lost(now);
                LoadError::Failed(deezer::Error::Unreachable(error))
            }
            Err(error) => {
                self.connection = Connection::Online;
                error
            }
        };
        self.favorites.failed(&toggle);
        let action = if toggle.favorite {
            "added to"
        } else {
            "removed from"
        };
        self.notice = Some(Notice {
            text: format!(
                "“{}” could not be {action} your Favorites: {}",
                toggle.title,
                failure(error)
            ),
            until: now + NOTICE_DURATION,
        });
    }

    /// `tracks`, with those that failed to play this session marked so.
    fn known_unplayable(&self, mut tracks: Vec<Track>) -> Vec<Track> {
        for track in &mut tracks {
            track.playable &= !self.unplayable.contains(&track.id);
        }
        tracks
    }

    /// Requests sent to Deezer whose response has not been applied yet.
    pub fn in_flight_requests(&self) -> usize {
        self.in_flight_requests
    }

    fn spawn(&mut self, work: impl Future<Output = Completion> + Send + 'static) {
        let completions = self.completion_sender.clone();
        self.in_flight_requests += 1;
        self.services.runtime.spawn(async move {
            // The receiver only goes away with the App, when nobody is left
            // to show the result to.
            let _ = completions.send(work.await);
        });
    }

    fn quit(&mut self) {
        let now = self.services.clock.now();
        self.services.player.stop(now);
        self.listen_ended(None);
        self.quit = true;
    }

    pub fn has_quit(&self) -> bool {
        self.quit
    }

    pub fn render(&self, frame: &mut Frame) {
        let area = frame.area();
        frame.render_widget(Block::new().style(theme::base()), area);
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            render_too_small(frame, area);
            return;
        }
        let [main, footer_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
        if let Some(sign_in) = self.account.sign_in_screen() {
            sign_in.render(frame, main);
            footer::render(
                frame,
                footer_area,
                &footer::sign_in_keys(),
                theme::DEFAULT_ACCENT,
            );
            return;
        }
        let now = self.services.clock.now();
        let accent = cover::accent(self.cover.as_ref());
        let now_playing = self.current.as_ref().and_then(|current| {
            let (state, heard_audio) = match &current.status {
                Status::Loading { .. } => (playback_screen::State::Loading, None),
                Status::Playing => (
                    playback_screen::State::Playing(self.services.player.progress(now)?),
                    self.services.player.heard_audio(now),
                ),
                Status::Failed(message) => (playback_screen::State::Failed(message), None),
            };
            Some(NowPlaying {
                track: &current.track,
                state,
                heard_audio,
                visualizer: &self.visualizer,
                cover: self.cover.as_ref(),
                favorite: self.favorites.contains(current.track.id),
            })
        });
        let next = self.queue.next();
        let offline = matches!(self.connection, Connection::Offline { .. });
        playback_screen::render(frame, main, now_playing.as_ref(), next);
        if self.search.is_open() || self.queue_popup.is_open() || self.library.is_open() {
            theme::dim(frame.buffer_mut(), main, accent);
        }
        // Drawn over the dimming: what they report happened on its own, and
        // a popup opened meanwhile must not hide it.
        playback_screen::render_indicators(
            frame,
            main,
            self.services.player.volume(),
            self.volume_problem.as_deref(),
            offline,
        );
        if let Some(notice) = self.notice.as_ref().filter(|notice| now < notice.until) {
            playback_screen::render_notice(frame, main, &notice.text);
        }
        let playing = self.current.as_ref().map(|current| current.track.id);
        let key_hints = if self.search.is_open() {
            self.search.render(frame, main, accent, playing, now);
            self.search.key_hints()
        } else if self.library.is_open() {
            self.library.render(frame, main, accent, playing);
            self.library.key_hints()
        } else if self.queue_popup.is_open() {
            let upcoming: Vec<_> = self
                .queue
                .queue()
                .into_iter()
                .flat_map(Queue::upcoming)
                .collect();
            self.queue_popup
                .render(frame, main, &upcoming, accent, playing);
            footer::queue_keys(self.services.player.progress(now).is_some(), next.is_some())
        } else {
            footer::playback_keys(self.services.player.progress(now).is_some(), next.is_some())
        };
        footer::render(frame, footer_area, &key_hints, accent);
    }
}

/// Work that ends in a Completion, whatever request it waits on.
type Work = Pin<Box<dyn Future<Output = Completion> + Send>>;

/// Telling Deezer of a Track marked or unmarked as a Favorite.
type FavoriteRequest = Pin<Box<dyn Future<Output = Result<(), LoadError>> + Send>>;

/// Builds a request with `build` unless Deezer is out of reach, waiting
/// until `offline_until`; `Err` says when to try again: once the network is
/// back, or once the rate limit allows.
fn send_due<R>(
    offline_until: Option<Instant>,
    now: Instant,
    build: impl FnOnce() -> Result<R, RateLimited>,
) -> Result<R, Instant> {
    if let Some(retry_at) = offline_until {
        return Err(retry_at);
    }
    build().map_err(|limited| now + limited.retry_after)
}

/// Sends `request` as `send_due` does, its answer to be handed back as
/// a Completion.
fn catalogue_request(
    deezer: &Deezer,
    offline_until: Option<Instant>,
    now: Instant,
    request: &CatalogueRequest,
) -> Result<Work, Instant> {
    send_due(offline_until, now, || {
        Ok(match request.clone() {
            CatalogueRequest::Artists { search, query } => {
                let request = deezer.search_artists(&query)?;
                Box::pin(async move {
                    Completion::Catalogue(CatalogueAnswer::Artists(search, request.await))
                }) as Work
            }
            CatalogueRequest::Albums { search, query } => {
                let request = deezer.search_albums(&query)?;
                Box::pin(async move {
                    Completion::Catalogue(CatalogueAnswer::Albums(search, request.await))
                })
            }
            CatalogueRequest::TopTracks(artist_id) => {
                let request = deezer.top_tracks(artist_id)?;
                Box::pin(async move {
                    Completion::Catalogue(CatalogueAnswer::TopTracks(artist_id, request.await))
                })
            }
            CatalogueRequest::ArtistAlbums(artist) => {
                let request = deezer.artist_albums(&artist)?;
                Box::pin(async move {
                    Completion::Catalogue(CatalogueAnswer::ArtistAlbums(artist.id, request.await))
                })
            }
            CatalogueRequest::AlbumTracks(album_id) => {
                let request = deezer.album_tracks(album_id)?;
                Box::pin(async move {
                    Completion::Catalogue(CatalogueAnswer::AlbumTracks(album_id, request.await))
                })
            }
        })
    })
}

/// Sends `request` as `send_due` does, its answer to be handed back as a
/// Completion.
fn library_request(
    deezer: &Deezer,
    session: &Session,
    offline_until: Option<Instant>,
    now: Instant,
    request: &LibraryRequest,
) -> Result<Work, Instant> {
    send_due(offline_until, now, || {
        let request = request.clone();
        Ok(match &request {
            LibraryRequest::FavoriteIds(_) => {
                let ids = deezer.favorite_ids(session)?;
                Box::pin(async move {
                    let answer = ids.await.map(LibraryAnswer::FavoriteIds);
                    Completion::Library(request, answer)
                }) as Work
            }
            LibraryRequest::Playlists(_) => {
                let playlists = deezer.playlists(session)?;
                Box::pin(async move {
                    let answer = playlists.await.map(LibraryAnswer::Playlists);
                    Completion::Library(request, answer)
                })
            }
            LibraryRequest::FavoriteTracks { ids, .. } => {
                let tracks = deezer.tracks(session, ids)?;
                Box::pin(async move {
                    let answer = tracks.await.map(LibraryAnswer::Tracks);
                    Completion::Library(request, answer)
                })
            }
            LibraryRequest::PlaylistTracks { playlist_id, .. } => {
                let tracks = deezer.playlist_tracks(session, *playlist_id)?;
                Box::pin(async move {
                    let answer = tracks.await.map(LibraryAnswer::Tracks);
                    Completion::Library(request, answer)
                })
            }
        })
    })
}

/// What to tell the Listener when a Track's media could not be loaded.
fn load_failure(error: LoadError, config_path: &Path) -> String {
    match error {
        LoadError::Failed(error) => format!("Playback could not start. {error}"),
        LoadError::Unavailable(reason) => format!("This Track cannot be played: {reason}"),
        LoadError::Changed(what) => deezer_changed(&what),
        LoadError::Malformed(what) => format!(
            "This Track cannot be played: {}",
            deezer_changed_for_track(&what)
        ),
        LoadError::SessionExpired => ARL_EXPIRED.to_owned(),
        LoadError::NoKey(KeyError {
            retrieval,
            configured,
        }) => {
            let config_path = config_path.display();
            let remedy = match configured {
                ConfiguredKey::Absent => {
                    format!("Check for an update of odn, or set decryption_key in {config_path}.")
                }
                ConfiguredKey::Mismatched => format!(
                    "The decryption_key in {config_path} does not match the expected key either: check for an update of odn."
                ),
            };
            format!(
                "Deezer changed its web player: the decryption key could not be retrieved ({retrieval}). {remedy}"
            )
        }
    }
}

/// Why a request about something else than a Track's media failed, for the
/// Listener.
fn failure(error: LoadError) -> String {
    match error {
        LoadError::Failed(error) => error.to_string(),
        LoadError::Unavailable(reason) => reason,
        LoadError::Changed(what) | LoadError::Malformed(what) => deezer_changed_for_track(&what),
        LoadError::SessionExpired => ARL_EXPIRED.to_owned(),
        LoadError::NoKey(error) => error.retrieval,
    }
}

fn play_failure(error: &PlayError) -> String {
    match error {
        PlayError::Undecodable(reason) => deezer_changed(reason),
        PlayError::Output(error) => format!("The sound card cannot play: {error}"),
    }
}

fn undecodable(reason: &str) -> String {
    format!("its media cannot be decoded ({reason})")
}

fn deezer_changed_for_track(what: &str) -> String {
    format!("Deezer changed something ({what}). Check for an update of odn.")
}

fn deezer_changed(what: &str) -> String {
    format!(
        "Deezer changed something and playback could not start ({what}). Check for an update of odn."
    )
}

fn render_too_small(frame: &mut Frame, area: Rect) {
    let message = Paragraph::new(vec![
        Line::styled("Terminal too small", theme::title(theme::RED)),
        Line::styled(
            format!(
                "Resize to at least {MIN_WIDTH}×{MIN_HEIGHT} (now {}×{})",
                area.width, area.height
            ),
            theme::dimmed(),
        ),
    ])
    .centered()
    .wrap(Wrap { trim: true });
    let [middle] = Layout::vertical([Constraint::Length(3)])
        .flex(Flex::Center)
        .areas(area);
    frame.render_widget(message, middle);
}
