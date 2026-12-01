use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph, Wrap};
use ratatui_image::picker::Picker;

use super::cover::{self, Cover};
use super::playback_screen::{self, NowPlaying};
use super::queue_popup::QueuePopup;
use super::search_popup::{KeyOutcome, SearchId, SearchPopup};
use super::sign_in_screen::{ArlSource, SignInScreen};
use super::{footer, theme};
use crate::arl_store::ArlStore;
use crate::clock::Clock;
use crate::deezer::{
    self, Album, AlbumId, Arl, Artist, ArtistId, ConfiguredKey, CoverId, Deezer, KeyError, Listen,
    ListenContext, LoadError, LoadedTrack, Quality, ReportError, Session, SignInError, Track,
    TrackId,
};
use crate::player::{PlayError, Player, Volume};
use crate::queue::Queue;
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
    /// Where the configuration file is, to point the Listener at it.
    pub config_path: PathBuf,
    /// How the terminal draws images: detected before the interface takes
    /// over the terminal.
    pub picker: Picker,
}

/// Work finished in the background, waiting to be applied to the
/// interface.
enum Completion {
    Search(SearchId, Result<Vec<Track>, deezer::Error>),
    ArtistSearch(SearchId, Result<Vec<Artist>, deezer::Error>),
    AlbumSearch(SearchId, Result<Vec<Album>, deezer::Error>),
    TopTracks(ArtistId, Result<Vec<Track>, deezer::Error>),
    ArtistAlbums(ArtistId, Result<Vec<Album>, deezer::Error>),
    AlbumTracks(AlbumId, Result<Vec<Track>, deezer::Error>),
    SignIn(Result<Session, SignInError>),
    Renewal(Result<Session, SignInError>),
    TrackLoaded(LoadId, Result<LoadedTrack, LoadError>),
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
}

enum Account {
    SignedOut(SignInScreen),
    SignedIn(Session),
    /// Deezer refused the session; the ARL is checked again to tell a stale
    /// session from an ARL that expired or was revoked. Nothing else is sent
    /// meanwhile.
    Renewing {
        session: Session,
        /// When the check is due to be sent; `None` once it has been.
        send_at: Option<Instant>,
    },
    /// Deezer no longer accepts the ARL. The Track playing finishes from
    /// memory, then the sign-in screen comes back with `problem`.
    Expired {
        problem: String,
    },
}

/// Identifies one Track load, so that a load overtaken by a later Enter is
/// dropped when it finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LoadId(u64);

/// Identifies one Queue, so that a Mix asked for by a Queue that has since
/// been replaced is dropped when it arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QueueId(u64);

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
}

/// A Mix that could not be fetched for lack of network. It is asked for
/// again even if its seed has ended meanwhile, so that the music resumes
/// once the network is back.
struct MixRetry {
    queue: QueueId,
    seed: Track,
    send_at: Instant,
}

/// A Track played before the current one, with where it was played from
/// for the Listen of its replay.
struct Played {
    track: Track,
    context: ListenContext,
}

/// What the Listen of a Track that started playing needs from its start.
struct Listening {
    since: SystemTime,
    quality: Quality,
}

/// The next Track, loaded while the current one plays so that it starts
/// without a wait. Held in memory only (ADR 0001).
struct Prefetch {
    track: Track,
    media: Prefetched,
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

/// The least time between two checks of the ARL after Deezer refused the
/// session, so that a session refused again right after its renewal is not
/// renewed in a loop. Also the wait before retrying a check that failed.
const RENEWAL_INTERVAL: Duration = Duration::from_secs(10);

const ARL_EXPIRED: &str = "Deezer no longer accepts your ARL: it expired or was revoked. Paste a fresh one to carry on where you were.";
const NO_LONGER_PAID: &str =
    "Your Deezer account is no longer on a paid offer: a paid Deezer subscription is required.";

pub struct App {
    services: Services,
    account: Account,
    search: SearchPopup,
    queue_popup: QueuePopup,
    current: Option<Current>,
    queue: Option<Queue>,
    queue_id: QueueId,
    /// Where the Listener started the Queue from, for its Listens.
    queue_context: Option<ListenContext>,
    prefetch: Option<Prefetch>,
    /// The Cover of the current Track, the only one held.
    cover: Option<Cover>,
    mix_retry: Option<MixRetry>,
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
    /// When the ARL was last checked again after Deezer refused the session.
    last_renewal: Option<Instant>,
    connection: Connection,
    /// Listens waiting to be sent, oldest first.
    pending_listens: VecDeque<Listen>,
    /// Until when the rate limit holds pending Listens back.
    listens_postponed_until: Option<Instant>,
    listens_in_flight: usize,
    /// Where background work hands its Completion back.
    completion_sender: Sender<Completion>,
    completions: Receiver<Completion>,
    in_flight_requests: usize,
    /// Why the volume could not be read or saved, for the Listener.
    volume_problem: Option<String>,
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
        let (completion_sender, completions) = channel();
        Self {
            services,
            account: Account::SignedOut(sign_in),
            search: SearchPopup::new(),
            queue_popup: QueuePopup::new(),
            current: None,
            queue: None,
            queue_id: QueueId(0),
            queue_context: None,
            prefetch: None,
            cover: None,
            mix_retry: None,
            notice: None,
            unplayable: HashSet::new(),
            unplayable_in_a_row: 0,
            played: Vec::new(),
            last_load: LoadId(0),
            last_renewal: None,
            connection: Connection::Online,
            pending_listens: VecDeque::new(),
            listens_postponed_until: None,
            listens_in_flight: 0,
            completion_sender,
            completions,
            in_flight_requests: 0,
            volume_problem,
            quit: false,
        }
    }

    pub fn handle_event(&mut self, event: Event) {
        // Resizes need no handling: every frame is laid out from the
        // terminal's current size.
        let key = match event {
            Event::Key(key) => key,
            Event::Paste(text) => {
                if let Account::SignedOut(sign_in) = &mut self.account {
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
        if let Account::SignedOut(sign_in) = &mut self.account {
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
        if self.queue_popup.is_open() {
            let upcoming = self
                .queue
                .as_ref()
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
                    self.search.open();
                }
                KeyCode::Char(' ') => self.services.player.toggle_pause(now),
                KeyCode::Char('n') => self.play_next(now),
                KeyCode::Char('p') => self.previous(now),
                KeyCode::Char('u') => self.queue_popup.open(),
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

    fn search_context(&self) -> ListenContext {
        ListenContext::Search {
            query: self.search.searched().to_owned(),
        }
    }

    /// Plays `track`, then `queue`, in place of whatever was playing and
    /// queued.
    fn start_queue(&mut self, queue: Queue, track: Track, context: ListenContext, now: Instant) {
        self.queue = Some(queue);
        self.queue_id = QueueId(self.queue_id.0 + 1);
        self.queue_context = Some(context.clone());
        self.prefetch = None;
        self.start(track, context, now);
    }

    /// Moves on to the next Track of the Queue, if it has one, using its
    /// media when it has already been loaded.
    fn play_next(&mut self, now: Instant) {
        let Some(queue) = &mut self.queue else {
            return;
        };
        let Some(track) = queue.advance() else {
            return;
        };
        let context = match queue.mix_seed_of(track.id) {
            Some(seed) => ListenContext::Mix { seed_id: seed.id },
            None => {
                let Some(context) = self.queue_context.clone() else {
                    return;
                };
                context
            }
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
                .as_ref()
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
                let result = self.services.player.seek(Duration::ZERO, now);
                self.playback_failed(result, now);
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
        if let (Some(current), Some(queue)) = (self.current.take(), &mut self.queue) {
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
        let result = self.services.player.seek(target, now);
        self.playback_failed(result, now);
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
                let next = self
                    .queue
                    .as_ref()
                    .and_then(Queue::next)
                    .map(|next| next.id);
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
                Completion::ArtistSearch(search, result) => {
                    self.artist_search_finished(search, result);
                }
                Completion::AlbumSearch(search, result) => {
                    self.album_search_finished(search, result);
                }
                Completion::TopTracks(artist, result) => {
                    let result = result.map(|tracks| self.known_unplayable(tracks));
                    self.search.receive_top_tracks(artist, result);
                }
                Completion::ArtistAlbums(artist, result) => {
                    self.search.receive_artist_albums(artist, result);
                }
                Completion::AlbumTracks(album, result) => self.search.receive_album(album, result),
                Completion::SignIn(verdict) => self.sign_in_finished(verdict),
                Completion::Renewal(verdict) => self.renewal_finished(verdict),
                Completion::TrackLoaded(load, loaded) => self.track_loaded(load, loaded),
                Completion::ListenReported(refused) => self.listen_reported(refused),
                Completion::Cover(id, image) => self.cover_arrived(&id, image),
                Completion::Mix {
                    queue,
                    seed,
                    tracks,
                } => self.mix_arrived(queue, seed, tracks),
            }
        }
        let now = self.services.clock.now();
        self.start_due_sign_in(now);
        self.start_due_renewal(now);
        self.start_due_load(now);
        self.follow_playback(now);
        self.start_due_mix_retry(now);
        self.start_due_mix(now);
        self.start_due_prefetch(now);
        self.start_due_listens(now);
        self.follow_cover();
        self.start_due_header_cover();
        if let Some(query) = self.search.due_search(now) {
            if let Some(retry_at) = self.offline_until(now) {
                self.search.search_offline(retry_at);
            } else {
                match self.services.deezer.search_tracks(query) {
                    Ok(request) => {
                        let search = self.search.search_sent();
                        self.spawn(async move { Completion::Search(search, request.await) });
                    }
                    Err(limited) => self.search.search_postponed(now + limited.retry_after),
                }
            }
        }
        if let Some(query) = self.search.due_artist_search(now) {
            if let Some(retry_at) = self.offline_until(now) {
                self.search.artist_search_postponed(retry_at);
            } else {
                match self.services.deezer.search_artists(query) {
                    Ok(request) => {
                        let search = self.search.artist_search_sent();
                        self.spawn(async move { Completion::ArtistSearch(search, request.await) });
                    }
                    Err(limited) => self
                        .search
                        .artist_search_postponed(now + limited.retry_after),
                }
            }
        }
        if let Some(query) = self.search.due_album_search(now) {
            if let Some(retry_at) = self.offline_until(now) {
                self.search.album_search_postponed(retry_at);
            } else {
                match self.services.deezer.search_albums(query) {
                    Ok(request) => {
                        let search = self.search.album_search_sent();
                        self.spawn(async move { Completion::AlbumSearch(search, request.await) });
                    }
                    Err(limited) => self
                        .search
                        .album_search_postponed(now + limited.retry_after),
                }
            }
        }
        if let Some(artist) = self.search.due_top_tracks(now) {
            if let Some(retry_at) = self.offline_until(now) {
                self.search.top_tracks_postponed(retry_at);
            } else {
                match self.services.deezer.top_tracks(artist) {
                    Ok(request) => {
                        self.search.top_tracks_sent();
                        self.spawn(async move { Completion::TopTracks(artist, request.await) });
                    }
                    Err(limited) => self.search.top_tracks_postponed(now + limited.retry_after),
                }
            }
        }
        if let Some(artist) = self.search.due_artist_albums(now) {
            if let Some(retry_at) = self.offline_until(now) {
                self.search.artist_albums_postponed(retry_at);
            } else {
                let artist_id = artist.id;
                match self.services.deezer.artist_albums(artist) {
                    Ok(request) => {
                        self.search.artist_albums_sent();
                        self.spawn(
                            async move { Completion::ArtistAlbums(artist_id, request.await) },
                        );
                    }
                    Err(limited) => self
                        .search
                        .artist_albums_postponed(now + limited.retry_after),
                }
            }
        }
        if let Some(album) = self.search.due_album(now) {
            if let Some(retry_at) = self.offline_until(now) {
                self.search.album_postponed(retry_at);
            } else {
                match self.services.deezer.album_tracks(album) {
                    Ok(request) => {
                        self.search.album_sent();
                        self.spawn(async move { Completion::AlbumTracks(album, request.await) });
                    }
                    Err(limited) => self.search.album_postponed(now + limited.retry_after),
                }
            }
        }
    }

    fn artist_search_finished(
        &mut self,
        search: SearchId,
        result: Result<Vec<Artist>, deezer::Error>,
    ) {
        if let Err(deezer::Error::Unreachable(_)) = result {
            let retry_at = self.network_lost(self.services.clock.now());
            if self.search.is_latest(search) {
                self.search.artist_search_postponed(retry_at);
            }
        } else {
            self.connection = Connection::Online;
            self.search.receive_artists(search, result);
        }
    }

    fn album_search_finished(
        &mut self,
        search: SearchId,
        result: Result<Vec<Album>, deezer::Error>,
    ) {
        if let Err(deezer::Error::Unreachable(_)) = result {
            let retry_at = self.network_lost(self.services.clock.now());
            if self.search.is_latest(search) {
                self.search.album_search_postponed(retry_at);
            }
        } else {
            self.connection = Connection::Online;
            self.search.receive_albums(search, result);
        }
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
            .header_cover_arrived(id, image.as_ref(), &self.services.picker);
        if let Some(cover) = self.cover.as_mut().filter(|cover| cover.id() == id) {
            cover.arrived(image, &self.services.picker);
        }
    }

    /// Fetches the Cover of the opened Artist or Album header, if one is
    /// due. Like the playing Track's Cover, it is not rate-limited.
    fn start_due_header_cover(&mut self) {
        let Some(id) = self.search.due_header_cover().cloned() else {
            return;
        };
        let request = self.services.deezer.cover(&id);
        self.search.header_cover_sent();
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
        let Account::SignedOut(sign_in) = &mut self.account else {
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
        let Account::SignedIn(session) = &self.account else {
            return;
        };
        let send_at = self
            .last_renewal
            .map_or(now, |last| now.max(last + RENEWAL_INTERVAL));
        self.account = Account::Renewing {
            session: session.clone(),
            send_at: Some(send_at),
        };
    }

    fn start_due_renewal(&mut self, now: Instant) {
        let Account::Renewing { session, send_at } = &mut self.account else {
            return;
        };
        if !send_at.is_some_and(|due| due <= now) {
            return;
        }
        match self.services.deezer.renew(session) {
            Ok(request) => {
                *send_at = None;
                self.last_renewal = Some(now);
                self.spawn(async move { Completion::Renewal(request.await) });
            }
            Err(limited) => *send_at = Some(now + limited.retry_after),
        }
    }

    fn renewal_finished(&mut self, verdict: Result<Session, SignInError>) {
        if !matches!(self.account, Account::Renewing { .. }) {
            return;
        }
        let now = self.services.clock.now();
        if let Err(SignInError::Failed(deezer::Error::Unreachable(_))) = verdict {
            self.network_lost(now);
        } else {
            self.connection = Connection::Online;
        }
        let Account::Renewing { send_at, .. } = &mut self.account else {
            return;
        };
        self.account = match verdict {
            Ok(session) => Account::SignedIn(session),
            Err(SignInError::Rejected) => Account::Expired {
                problem: ARL_EXPIRED.to_owned(),
            },
            Err(SignInError::FreeAccount) => Account::Expired {
                problem: NO_LONGER_PAID.to_owned(),
            },
            // Not being able to check the ARL says nothing about it: it is
            // checked again later, and the Listener is not signed out.
            Err(SignInError::Failed(_)) => {
                *send_at = Some(now + RENEWAL_INTERVAL);
                return;
            }
        };
    }

    fn start_due_load(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        let Account::SignedIn(session) = &self.account else {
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
        if let Some(retry_at) = offline_until {
            *send_at = Some(retry_at);
            return;
        }
        let load = *load;
        match self.services.deezer.load_track(session, track.id) {
            Ok(request) => {
                *send_at = None;
                self.spawn(async move { Completion::TrackLoaded(load, request.await) });
            }
            Err(limited) => *send_at = Some(now + limited.retry_after),
        }
    }

    fn track_loaded(&mut self, load: LoadId, loaded: Result<LoadedTrack, LoadError>) {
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
        match self.play(loaded, now) {
            Ok((status, listening)) => {
                if let Some(current) = &mut self.current {
                    current.status = status;
                    current.listening = listening;
                }
            }
            Err(reason) => {
                if let Some(current) = self.current.take() {
                    self.skip(current.track, current.context, reason, now);
                }
            }
        }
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
            Ok(LoadedTrack { media, quality }) => match self.services.player.play(media, now) {
                Err(PlayError::Undecodable(reason)) => return Err(undecodable(&reason)),
                Ok(()) => {
                    self.unplayable_in_a_row = 0;
                    (
                        Status::Playing,
                        Some(Listening {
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
        } else if self.queue.as_ref().and_then(Queue::next).is_none() {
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
        let Account::SignedIn(session) = &self.account else {
            return;
        };
        if self.mix_retry.is_some() {
            return;
        }
        let (Some(current), Some(queue)) = (&mut self.current, &self.queue) else {
            return;
        };
        if !matches!(current.status, Status::Playing)
            || !current.mix_due.is_some_and(|due| due <= now)
            || !queue.wants_mix()
        {
            return;
        }
        if let Some(retry_at) = offline_until {
            current.mix_due = Some(retry_at);
            return;
        }
        match self.services.deezer.mix(session, current.track.id) {
            Ok(request) => {
                current.mix_due = None;
                let queue = self.queue_id;
                let seed = current.track.clone();
                self.spawn(async move {
                    Completion::Mix {
                        queue,
                        seed,
                        tracks: request.await,
                    }
                });
            }
            Err(limited) => current.mix_due = Some(now + limited.retry_after),
        }
    }

    /// Asks again for a Mix that could not be fetched for lack of network.
    fn start_due_mix_retry(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        let Account::SignedIn(session) = &self.account else {
            return;
        };
        let Some(retry) = &mut self.mix_retry else {
            return;
        };
        if retry.queue != self.queue_id {
            self.mix_retry = None;
            return;
        }
        if retry.send_at > now {
            return;
        }
        if let Some(retry_at) = offline_until {
            retry.send_at = retry_at;
            return;
        }
        match self.services.deezer.mix(session, retry.seed.id) {
            Ok(request) => {
                let Some(MixRetry { queue, seed, .. }) = self.mix_retry.take() else {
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
            Err(limited) => retry.send_at = now + limited.retry_after,
        }
    }

    fn mix_arrived(&mut self, queue: QueueId, seed: Track, tracks: Result<Vec<Track>, LoadError>) {
        if matches!(tracks, Err(LoadError::SessionExpired)) && queue == self.queue_id {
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
            if queue == self.queue_id {
                self.mix_retry = Some(MixRetry {
                    queue,
                    seed,
                    send_at,
                });
            }
            return;
        }
        self.connection = Connection::Online;
        // A Mix that could not be fetched is asked for again with the next
        // Track; until then the Queue plays what it has.
        if let (Some(current_queue), Ok(tracks)) = (&mut self.queue, tracks)
            && queue == self.queue_id
        {
            current_queue.add_mix(seed, tracks);
        }
    }

    /// Loads the next Track while the current one plays.
    fn start_due_prefetch(&mut self, now: Instant) {
        let offline_until = self.offline_until(now);
        if !matches!(self.account, Account::SignedIn(_))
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
        let Some(next) = self.queue.as_ref().and_then(Queue::next) else {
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
            });
        }
        let Some(Prefetch {
            track,
            media: Prefetched::Loading { load, send_at },
        }) = &mut self.prefetch
        else {
            return;
        };
        if !send_at.is_some_and(|due| due <= now) {
            return;
        }
        if let Some(retry_at) = offline_until {
            *send_at = Some(retry_at);
            return;
        }
        let Account::SignedIn(session) = &self.account else {
            return;
        };
        let load = *load;
        match self.services.deezer.load_track(session, track.id) {
            Ok(request) => {
                *send_at = None;
                self.spawn(async move { Completion::TrackLoaded(load, request.await) });
            }
            Err(limited) => *send_at = Some(now + limited.retry_after),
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
                let next = self
                    .queue
                    .as_ref()
                    .and_then(Queue::next)
                    .map(|next| next.id);
                self.listen_ended(next);
                self.leave_current();
            }
        }
        if let Account::Expired { problem } = &self.account {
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
                self.account = Account::SignedOut(SignInScreen::with_problem(problem.clone()));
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
            listening: Some(Listening { since, quality }),
            ..
        }) = &self.current
        else {
            return;
        };
        self.pending_listens.push_back(Listen {
            track_id: track.id,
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
        let Account::SignedIn(session) = &self.account else {
            return;
        };
        // A failed report is not retried, so Listens wait until another
        // request has found Deezer reachable again rather than serve as a
        // retry themselves.
        if matches!(self.connection, Connection::Offline { .. }) {
            return;
        }
        if self
            .listens_postponed_until
            .is_some_and(|until| now < until)
        {
            return;
        }
        self.listens_postponed_until = None;
        let mut requests = Vec::new();
        while let Some(listen) = self.pending_listens.front() {
            match self.services.deezer.report_listen(session, listen) {
                Ok(request) => {
                    if let Some(listen) = self.pending_listens.pop_front() {
                        requests.push((listen, request));
                    }
                }
                Err(limited) => {
                    self.listens_postponed_until = Some(now + limited.retry_after);
                    break;
                }
            }
        }
        for (listen, request) in requests {
            self.listens_in_flight += 1;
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
    /// renewed, since every Listen must reach Deezer (ADR 0002).
    fn listen_reported(&mut self, refused: Option<Listen>) {
        self.listens_in_flight -= 1;
        if let Some(listen) = refused {
            self.pending_listens.push_front(listen);
            self.session_expired(self.services.clock.now());
        }
    }

    /// Whether Listens are still on their way to Deezer, so that closing
    /// the player can wait for them.
    pub fn is_reporting_listens(&self) -> bool {
        !self.pending_listens.is_empty() || self.listens_in_flight > 0
    }

    fn sign_in_finished(&mut self, verdict: Result<Session, SignInError>) {
        let Account::SignedOut(sign_in) = &mut self.account else {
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
            self.account = Account::SignedIn(session);
        }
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
        if let Account::SignedOut(sign_in) = &self.account {
            sign_in.render(frame, main);
            footer::render(frame, footer_area, &footer::sign_in_keys());
            return;
        }
        let now = self.services.clock.now();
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
                cover: self.cover.as_ref(),
            })
        });
        let next = self.queue.as_ref().and_then(Queue::next);
        let offline = matches!(self.connection, Connection::Offline { .. });
        playback_screen::render(
            frame,
            main,
            now_playing.as_ref(),
            next,
            self.services.player.volume(),
            self.volume_problem.as_deref(),
            offline,
        );
        if let Some(notice) = self.notice.as_ref().filter(|notice| now < notice.until) {
            playback_screen::render_notice(frame, main, &notice.text);
        }
        let key_hints = if self.search.is_open() {
            self.search
                .render(frame, main, cover::accent(self.cover.as_ref()));
            self.search.key_hints()
        } else if self.queue_popup.is_open() {
            let upcoming: Vec<_> = self.queue.iter().flat_map(Queue::upcoming).collect();
            self.queue_popup.render(frame, main, &upcoming);
            footer::queue_keys(self.services.player.progress(now).is_some(), next.is_some())
        } else {
            footer::playback_keys(self.services.player.progress(now).is_some(), next.is_some())
        };
        footer::render(frame, footer_area, &key_hints);
    }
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
