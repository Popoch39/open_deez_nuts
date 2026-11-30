use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph, Wrap};

use super::playback_screen::{self, NowPlaying};
use super::search_popup::{KeyOutcome, SearchId, SearchPopup};
use super::sign_in_screen::{ArlSource, SignInScreen};
use super::{footer, theme};
use crate::arl_store::ArlStore;
use crate::clock::Clock;
use crate::deezer::{
    self, Arl, ConfiguredKey, Deezer, KeyError, LoadError, Session, SignInError, Track,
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
}

/// Work finished in the background, waiting to be applied to the
/// interface.
enum Completion {
    Search(SearchId, Result<Vec<Track>, deezer::Error>),
    SignIn(Result<Session, SignInError>),
    TrackLoaded(LoadId, Result<Vec<u8>, LoadError>),
    Mix {
        queue: QueueId,
        seed: Track,
        tracks: Result<Vec<Track>, LoadError>,
    },
}

enum Account {
    SignedOut(SignInScreen),
    SignedIn(Session),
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
    Loaded(Result<Vec<u8>, LoadError>),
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

enum Direction {
    Backward,
    Forward,
}

/// Below this, the playback screen cannot be laid out without overlapping.
const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;

pub struct App {
    services: Services,
    account: Account,
    search: SearchPopup,
    current: Option<Current>,
    queue: Option<Queue>,
    queue_id: QueueId,
    prefetch: Option<Prefetch>,
    mix_retry: Option<MixRetry>,
    last_load: LoadId,
    connection: Connection,
    completions: (Sender<Completion>, Receiver<Completion>),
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
        Self {
            services,
            account: Account::SignedOut(sign_in),
            search: SearchPopup::new(),
            current: None,
            queue: None,
            queue_id: QueueId(0),
            prefetch: None,
            mix_retry: None,
            last_load: LoadId(0),
            connection: Connection::Online,
            completions: channel(),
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
                    self.start_alone(track, now);
                    return;
                }
                KeyOutcome::Ignored => {}
            }
        }
        // Shift is reported with the characters it types, such as `+`.
        if key.modifiers.difference(KeyModifiers::SHIFT).is_empty() {
            match key.code {
                KeyCode::Char('q') => self.quit(),
                KeyCode::Char('/') => self.search.open(),
                KeyCode::Char(' ') => self.services.player.toggle_pause(now),
                KeyCode::Char('n') => self.play_next(now),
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

    /// Plays `track` on its own, in place of whatever was playing and
    /// queued.
    fn start_alone(&mut self, track: Track, now: Instant) {
        self.queue = Some(Queue::single(track.clone()));
        self.queue_id = QueueId(self.queue_id.0 + 1);
        self.prefetch = None;
        self.start(track, now);
    }

    /// Moves on to the next Track of the Queue, if it has one, using its
    /// media when it has already been loaded.
    fn play_next(&mut self, now: Instant) {
        let Some(track) = self.queue.as_mut().and_then(Queue::advance) else {
            return;
        };
        match self.prefetch.take() {
            Some(prefetch) if prefetch.track.id == track.id => {
                self.services.player.stop();
                let status = match prefetch.media {
                    Prefetched::Loading { load, send_at } => Status::Loading { load, send_at },
                    Prefetched::Loaded(media) => self.play(media, now),
                };
                self.current = Some(Current {
                    track,
                    status,
                    mix_due: Some(now),
                });
            }
            _ => self.start(track, now),
        }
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
        self.playback_failed(result);
    }

    fn set_volume(&mut self, volume: Volume, now: Instant) {
        let result = self.services.player.set_volume(volume, now);
        self.playback_failed(result);
        self.volume_problem = self.services.volume_store.save(volume).err().map(|error| {
            format!(
                "not remembered in {}: {error}",
                self.services.volume_store.path().display()
            )
        });
    }

    /// Shows why playback stopped, if it did.
    fn playback_failed(&mut self, result: Result<(), PlayError>) {
        if let Err(error) = result
            && let Some(current) = &mut self.current
        {
            current.status = Status::Failed(play_failure(&error));
        }
    }

    /// Stops what was playing and loads `track` in its place.
    fn start(&mut self, track: Track, now: Instant) {
        self.services.player.stop();
        self.current = Some(Current {
            track,
            status: Status::Loading {
                load: self.new_load(),
                send_at: Some(now),
            },
            mix_due: Some(now),
        });
    }

    fn new_load(&mut self) -> LoadId {
        self.last_load = LoadId(self.last_load.0 + 1);
        self.last_load
    }

    /// Applies the background work that has finished and starts the work
    /// that has become due. Called on every frame.
    pub fn update(&mut self) {
        while let Ok(completion) = self.completions.1.try_recv() {
            self.in_flight_requests -= 1;
            match completion {
                Completion::Search(search, result) => self.search_finished(search, result),
                Completion::SignIn(verdict) => self.sign_in_finished(verdict),
                Completion::TrackLoaded(load, media) => self.track_loaded(load, media),
                Completion::Mix {
                    queue,
                    seed,
                    tracks,
                } => self.mix_arrived(queue, seed, tracks),
            }
        }
        let now = self.services.clock.now();
        self.start_due_sign_in(now);
        self.start_due_load(now);
        self.follow_playback(now);
        self.start_due_mix_retry(now);
        self.start_due_mix(now);
        self.start_due_prefetch(now);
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
    }

    fn search_finished(&mut self, search: SearchId, result: Result<Vec<Track>, deezer::Error>) {
        if let Err(deezer::Error::Unreachable(_)) = result {
            let retry_at = self.network_lost(self.services.clock.now());
            if self.search.is_latest(search) {
                self.search.search_offline(retry_at);
            }
        } else {
            self.connection = Connection::Online;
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

    fn track_loaded(&mut self, load: LoadId, media: Result<Vec<u8>, LoadError>) {
        let now = self.services.clock.now();
        let is_prefetch = self.prefetch.as_ref().is_some_and(|prefetch| {
            matches!(prefetch.media, Prefetched::Loading { load: loading, .. } if loading == load)
        });
        if is_prefetch {
            let media = if let Err(LoadError::Failed(deezer::Error::Unreachable(_))) = media {
                Prefetched::Loading {
                    load,
                    send_at: Some(self.network_lost(now)),
                }
            } else {
                self.connection = Connection::Online;
                Prefetched::Loaded(media)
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
        let status = if let Err(LoadError::Failed(deezer::Error::Unreachable(_))) = media {
            // The Track stays the one to play, and is loaded again once the
            // network is back.
            Status::Loading {
                load,
                send_at: Some(self.network_lost(now)),
            }
        } else {
            self.connection = Connection::Online;
            self.play(media, now)
        };
        if let Some(current) = &mut self.current {
            current.status = status;
        }
    }

    fn play(&mut self, media: Result<Vec<u8>, LoadError>, now: Instant) -> Status {
        match media {
            Ok(media) => match self.services.player.play(media, now) {
                Ok(()) => Status::Playing,
                Err(error) => Status::Failed(play_failure(&error)),
            },
            Err(error) => Status::Failed(load_failure(error, &self.services.config_path)),
        }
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
                current.status = Status::Failed(play_failure(&error));
            } else if self.services.player.progress(now).is_none() {
                self.current = None;
            }
        }
        if self.current.is_none() {
            self.play_next(now);
        }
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

    /// Requests sent to Deezer whose response has not been applied yet.
    pub fn in_flight_requests(&self) -> usize {
        self.in_flight_requests
    }

    fn spawn(&mut self, work: impl Future<Output = Completion> + Send + 'static) {
        let completions = self.completions.0.clone();
        self.in_flight_requests += 1;
        self.services.runtime.spawn(async move {
            // The receiver only goes away with the App, when nobody is left
            // to show the result to.
            let _ = completions.send(work.await);
        });
    }

    fn quit(&mut self) {
        self.services.player.stop();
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
        let key_hints = if self.search.is_open() {
            self.search.render(frame, main);
            self.search.key_hints()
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
