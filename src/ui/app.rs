use std::collections::HashSet;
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
use crate::player::{PlayError, Player};
use crate::queue::Queue;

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
    current: Option<Current>,
    queue: Option<Queue>,
    queue_id: QueueId,
    prefetch: Option<Prefetch>,
    notice: Option<Notice>,
    /// Tracks that failed to play this session, dimmed wherever they are
    /// listed again.
    unplayable: HashSet<u64>,
    /// Unplayable Tracks met since a Track last started playing.
    unplayable_in_a_row: usize,
    last_load: LoadId,
    completions: (Sender<Completion>, Receiver<Completion>),
    in_flight_requests: usize,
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
        Self {
            services,
            account: Account::SignedOut(sign_in),
            search: SearchPopup::new(),
            current: None,
            queue: None,
            queue_id: QueueId(0),
            prefetch: None,
            notice: None,
            unplayable: HashSet::new(),
            unplayable_in_a_row: 0,
            last_load: LoadId(0),
            completions: channel(),
            in_flight_requests: 0,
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
        if key.modifiers.is_empty() {
            match key.code {
                KeyCode::Char('q') => self.quit(),
                KeyCode::Char('/') => self.search.open(),
                KeyCode::Char(' ') => self.services.player.toggle_pause(now),
                KeyCode::Char('n') => self.play_next(now),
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
                    Prefetched::Loaded(media) => match self.play(media, now) {
                        Ok(status) => status,
                        Err(reason) => return self.skip(track, reason, now),
                    },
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
                Completion::Search(search, result) => {
                    let result = result.map(|tracks| self.known_unplayable(tracks));
                    self.search.receive(search, result);
                }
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
        self.start_due_mix(now);
        self.start_due_prefetch(now);
        if let Some(query) = self.search.due_search(now) {
            match self.services.deezer.search_tracks(query) {
                Ok(request) => {
                    let search = self.search.search_sent();
                    self.spawn(async move { Completion::Search(search, request.await) });
                }
                Err(limited) => self.search.search_postponed(now + limited.retry_after),
            }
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
        if let Some(prefetch) = &mut self.prefetch
            && matches!(prefetch.media, Prefetched::Loading { load: loading, .. } if loading == load)
        {
            prefetch.media = Prefetched::Loaded(media);
            return;
        }
        let is_current = self.current.as_ref().is_some_and(|current| {
            matches!(current.status, Status::Loading { load: loading, .. } if loading == load)
        });
        if !is_current {
            return;
        }
        let now = self.services.clock.now();
        match self.play(media, now) {
            Ok(status) => {
                if let Some(current) = &mut self.current {
                    current.status = status;
                }
            }
            Err(reason) => {
                if let Some(current) = self.current.take() {
                    self.skip(current.track, reason, now);
                }
            }
        }
    }

    /// Hands `media` to the Player. Fails with Deezer's reason when the
    /// Track cannot be played at all, so that it can be skipped.
    fn play(&mut self, media: Result<Vec<u8>, LoadError>, now: Instant) -> Result<Status, String> {
        Ok(match media {
            Ok(media) => match self.services.player.play(media, now) {
                Ok(()) => {
                    self.unplayable_in_a_row = 0;
                    Status::Playing
                }
                Err(error) => Status::Failed(play_failure(&error)),
            },
            Err(LoadError::Unavailable(reason)) => return Err(reason),
            Err(error) => Status::Failed(load_failure(error, &self.services.config_path)),
        })
    }

    /// Moves past `track`, which cannot be played, to the next Track of the
    /// Queue, saying so. With nothing to move on to, or after too many in a
    /// row, `track` stays on screen with the reason.
    fn skip(&mut self, track: Track, reason: String, now: Instant) {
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
        let Account::SignedIn(session) = &self.account else {
            return;
        };
        let (Some(current), Some(queue)) = (&mut self.current, &self.queue) else {
            return;
        };
        if !matches!(current.status, Status::Playing)
            || !current.mix_due.is_some_and(|due| due <= now)
            || !queue.wants_mix()
        {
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

    fn mix_arrived(&mut self, queue: QueueId, seed: Track, tracks: Result<Vec<Track>, LoadError>) {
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
        playback_screen::render(frame, main, now_playing.as_ref(), next);
        if let Some(notice) = self.notice.as_ref().filter(|notice| now < notice.until) {
            playback_screen::render_notice(frame, main, &notice.text);
        }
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
