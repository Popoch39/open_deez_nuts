//! The Media Controls over MPRIS, the D-Bus interface through which Linux
//! desktops reach media players: media keys, media widgets, lock screens.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use mpris_server::zbus::{self, fdo};
use mpris_server::{
    LoopStatus, Metadata, PlaybackRate, PlaybackStatus, PlayerInterface, Property, RootInterface,
    Server, Signal, Time, TrackId, Volume,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{Command, MediaControls, Position, State, Status};
use crate::clock::Clock;

/// The player's name on the bus, after `org.mpris.MediaPlayer2.`.
const BUS_NAME: &str = "odn";
/// What the desktop calls the player.
const IDENTITY: &str = "Open Deez Nuts";

/// The Media Controls published on the session bus.
pub struct Mpris {
    commands: Receiver<Command>,
    shown: Arc<Mutex<Shown>>,
    /// Hands what changed to the task that tells the desktop, in order.
    changes: UnboundedSender<Change>,
}

/// What the desktop reads back whenever it asks.
struct Shown {
    state: State,
    position: Position,
}

enum Change {
    State(State),
    Seeked(Position),
}

impl Mpris {
    /// Publishes the player on the session bus. Fails where there is none,
    /// as over SSH, or when another player already holds the name.
    pub fn start(runtime: &tokio::runtime::Handle, clock: Arc<dyn Clock>) -> zbus::Result<Self> {
        let (command_sender, commands) = channel();
        let shown = Arc::new(Mutex::new(Shown {
            state: State {
                track: None,
                status: Status::Stopped,
            },
            position: Position {
                elapsed: Duration::ZERO,
                at: clock.now(),
            },
        }));
        let player = Player {
            commands: command_sender,
            shown: shown.clone(),
            clock: clock.clone(),
        };
        let server = runtime.block_on(Server::new(BUS_NAME, player))?;
        let (changes, pending) = unbounded_channel();
        runtime.spawn(tell_the_desktop(server, pending, clock));
        Ok(Self {
            commands,
            shown,
            changes,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shown> {
        lock(&self.shown)
    }
}

impl MediaControls for Mpris {
    fn take_commands(&mut self) -> Vec<Command> {
        self.commands.try_iter().collect()
    }

    fn show(&mut self, state: &State, position: Position) {
        *self.lock() = Shown {
            state: state.clone(),
            position,
        };
        // Only fails once the task is gone with the runtime, at quit time,
        // when nobody is left to tell.
        let _ = self.changes.send(Change::State(state.clone()));
    }

    fn seeked(&mut self, position: Position) {
        self.lock().position = position;
        // As in `show`.
        let _ = self.changes.send(Change::Seeked(position));
    }
}

/// A panic elsewhere cannot leave what is shown half-written: each write
/// replaces whole values.
fn lock(shown: &Mutex<Shown>) -> std::sync::MutexGuard<'_, Shown> {
    shown.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Signals each change to the desktop, which otherwise only learns of them
/// by asking. Ends with the player, or once the bus is gone.
async fn tell_the_desktop(
    server: Server<Player>,
    mut pending: UnboundedReceiver<Change>,
    clock: Arc<dyn Clock>,
) {
    while let Some(change) = pending.recv().await {
        let told = match change {
            Change::State(state) => {
                let playable = state.track.is_some();
                server
                    .properties_changed([
                        Property::PlaybackStatus(playback_status(state.status)),
                        Property::Metadata(metadata(&state)),
                        Property::CanPlay(playable),
                        Property::CanPause(playable),
                        Property::CanGoNext(playable),
                        Property::CanGoPrevious(playable),
                    ])
                    .await
            }
            Change::Seeked(position) => {
                let status = lock(&server.imp().shown).state.status;
                server
                    .emit(Signal::Seeked {
                        position: time(elapsed_at(position, status, &*clock)),
                    })
                    .await
            }
        };
        // A bus that stopped answering will not answer later changes
        // either; the player carries on without its Media Controls.
        if told.is_err() {
            return;
        }
    }
}

/// Answers the desktop's calls on the bus.
struct Player {
    commands: Sender<Command>,
    shown: Arc<Mutex<Shown>>,
    clock: Arc<dyn Clock>,
}

impl Player {
    fn send(&self, command: Command) -> fdo::Result<()> {
        self.commands
            .send(command)
            .map_err(|_| fdo::Error::Failed("the player has quit".to_owned()))
    }

    fn playable(&self) -> bool {
        lock(&self.shown).state.track.is_some()
    }
}

fn not_supported<T>(what: &str) -> fdo::Result<T> {
    Err(fdo::Error::NotSupported(format!("{what} is not supported")))
}

impl RootInterface for Player {
    async fn raise(&self) -> fdo::Result<()> {
        not_supported("Raise")
    }

    async fn quit(&self) -> fdo::Result<()> {
        not_supported("Quit")
    }

    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_fullscreen(&self, _fullscreen: bool) -> zbus::Result<()> {
        Ok(not_supported("Fullscreen")?)
    }

    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn identity(&self) -> fdo::Result<String> {
        Ok(IDENTITY.to_owned())
    }

    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok(BUS_NAME.to_owned())
    }

    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

impl PlayerInterface for Player {
    async fn next(&self) -> fdo::Result<()> {
        self.send(Command::Next)
    }

    async fn previous(&self) -> fdo::Result<()> {
        self.send(Command::Previous)
    }

    async fn pause(&self) -> fdo::Result<()> {
        self.send(Command::Pause)
    }

    async fn play_pause(&self) -> fdo::Result<()> {
        self.send(Command::PlayPause)
    }

    async fn stop(&self) -> fdo::Result<()> {
        not_supported("Stop")
    }

    async fn play(&self) -> fdo::Result<()> {
        self.send(Command::Play)
    }

    // CanSeek is false, so MPRIS asks these to do nothing rather than fail.
    async fn seek(&self, _offset: Time) -> fdo::Result<()> {
        Ok(())
    }

    async fn set_position(&self, _track_id: TrackId, _position: Time) -> fdo::Result<()> {
        Ok(())
    }

    async fn open_uri(&self, _uri: String) -> fdo::Result<()> {
        not_supported("OpenUri")
    }

    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(playback_status(lock(&self.shown).state.status))
    }

    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(LoopStatus::None)
    }

    async fn set_loop_status(&self, _loop_status: LoopStatus) -> zbus::Result<()> {
        Ok(not_supported("LoopStatus")?)
    }

    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn set_rate(&self, _rate: PlaybackRate) -> zbus::Result<()> {
        Ok(not_supported("Rate")?)
    }

    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_shuffle(&self, _shuffle: bool) -> zbus::Result<()> {
        Ok(not_supported("Shuffle")?)
    }

    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(metadata(&lock(&self.shown).state))
    }

    // The volume is set in the terminal only.
    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(1.0)
    }

    async fn set_volume(&self, _volume: Volume) -> zbus::Result<()> {
        Ok(not_supported("Volume")?)
    }

    async fn position(&self) -> fdo::Result<Time> {
        let shown = lock(&self.shown);
        Ok(time(elapsed_at(
            shown.position,
            shown.state.status,
            &*self.clock,
        )))
    }

    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(self.playable())
    }

    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(self.playable())
    }

    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(self.playable())
    }

    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(self.playable())
    }

    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

fn playback_status(status: Status) -> PlaybackStatus {
    match status {
        Status::Stopped => PlaybackStatus::Stopped,
        Status::Playing => PlaybackStatus::Playing,
        Status::Paused => PlaybackStatus::Paused,
    }
}

fn metadata(state: &State) -> Metadata {
    let Some(track) = &state.track else {
        return Metadata::new();
    };
    let mut metadata = Metadata::builder()
        .title(track.title.as_str())
        .artist([track.artist.as_str()])
        .album(track.album.as_str())
        .length(time(track.duration))
        .build();
    // Deezer's ids are digits, which always make a valid object path.
    metadata.set_trackid(TrackId::try_from(format!("/odn/track/{}", track.id)).ok());
    metadata.set_art_url(track.cover_url.clone());
    metadata
}

/// Where playback is now: while playing, it moved on since it was shown.
fn elapsed_at(position: Position, status: Status, clock: &dyn Clock) -> Duration {
    match status {
        Status::Playing => position.elapsed + clock.now().saturating_duration_since(position.at),
        Status::Paused | Status::Stopped => position.elapsed,
    }
}

fn time(duration: Duration) -> Time {
    Time::from_micros(i64::try_from(duration.as_micros()).unwrap_or(i64::MAX))
}
