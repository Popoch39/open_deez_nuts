//! The Media Controls: the desktop's own playback controls (media keys,
//! the desktop's media widget, the lock screen), which drive the player
//! without going back to the terminal.

use std::time::{Duration, Instant};

use crate::deezer::TrackId;

mod mpris;

pub use mpris::Mpris;

/// What the desktop asks the player to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
}

/// What the desktop shows of the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The current Track, from the moment it is started.
    pub track: Option<ShownTrack>,
    pub status: Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Nothing is heard and nothing is paused: no Track yet, or one still
    /// loading or failed.
    Stopped,
    Playing,
    Paused,
}

/// What the desktop shows of a Track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownTrack {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Duration,
    /// Where the desktop fetches the Cover from, when there is one.
    pub cover_url: Option<String>,
}

/// How far into the Track playback was at `at`; while playing, the desktop
/// moves it on by itself from there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub elapsed: Duration,
    pub at: Instant,
}

/// Where the desktop's playback controls reach the player.
pub trait MediaControls: Send {
    /// The commands received since the last call, oldest first.
    fn take_commands(&mut self) -> Vec<Command>;

    /// Shows `state`, which differs from the last one shown.
    fn show(&mut self, state: &State, position: Position);

    /// Tells the desktop the Track jumped to `position`, as playing on from
    /// the last one shown would not have brought it there.
    fn seeked(&mut self, position: Position);
}

/// Stands in when the desktop offers no Media Controls, as over SSH or on
/// a bare TTY: the player works the same without them.
pub struct Unavailable;

impl MediaControls for Unavailable {
    fn take_commands(&mut self) -> Vec<Command> {
        Vec::new()
    }

    fn show(&mut self, _state: &State, _position: Position) {}

    fn seeked(&mut self, _position: Position) {}
}
