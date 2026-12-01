//! The player: playback and audio output.

mod decoder;
mod sound_card;
mod spectrum;

use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

use decoder::{Decoded, Decoder};
pub use sound_card::SoundCard;
pub use spectrum::spectrum;

use crate::media::Media;

/// How far ahead of what is heard the output is fed, so that it never runs
/// dry between two updates.
const LEAD: Duration = Duration::from_secs(1);
/// How many frames of what is being heard the Visualizer analyses.
const HEARD_WINDOW: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

/// The audio output failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputError(String);

impl OutputError {
    pub fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

impl fmt::Display for OutputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Where decoded audio goes. The real output is the sound card; tests capture
/// it in memory instead.
pub trait AudioSink: Send {
    /// Starts a new stream of samples in `format`, dropping anything still
    /// buffered.
    fn begin(&mut self, format: AudioFormat) -> Result<(), OutputError>;
    /// Hands interleaved samples to the output, to be heard after those
    /// already handed.
    fn play(&mut self, samples: &[f32]) -> Result<(), OutputError>;
    /// Silences the output, keeping what is buffered for `resume`.
    fn pause(&mut self);
    fn resume(&mut self);
    /// Silences the output and drops anything still buffered.
    fn stop(&mut self);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayError {
    /// The media is not audio this player can decode.
    Undecodable(String),
    Output(OutputError),
}

impl fmt::Display for PlayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undecodable(reason) => write!(formatter, "the media cannot be decoded: {reason}"),
            Self::Output(error) => write!(formatter, "the audio output failed: {error}"),
        }
    }
}

impl std::error::Error for PlayError {}

/// Where playback stands in the current Track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub elapsed: Duration,
    /// Unknown when the media does not say how long it is.
    pub total: Option<Duration>,
    pub paused: bool,
}

/// What was heard of a Track once it stopped playing, for its Listen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    /// Time spent playing: pauses and the parts skipped by seeking left
    /// out.
    pub duration: Duration,
    pub pauses: u32,
    pub seeks: u32,
}

/// The audio being heard right now, mixed down to mono, for the
/// Visualizer.
#[derive(Debug, Clone, PartialEq)]
pub struct HeardAudio {
    /// The latest samples heard, oldest first.
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// When they were heard.
    pub at: Instant,
}

/// The player's own volume, applied to the samples before they reach the
/// output, so that the system mixer is left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume(u8);

impl Volume {
    pub const MAX: Self = Self(100);
    const STEP: u8 = 5;

    /// Clamped to [`Volume::MAX`].
    pub fn from_percent(percent: u8) -> Self {
        Self(percent.min(Self::MAX.0))
    }

    pub fn percent(self) -> u8 {
        self.0
    }

    pub fn louder(self) -> Self {
        Self::from_percent(self.0.saturating_add(Self::STEP))
    }

    pub fn quieter(self) -> Self {
        Self(self.0.saturating_sub(Self::STEP))
    }

    /// Loudness is heard on a curve rather than in a straight line: a cubic
    /// one makes every step sound about as large as the others.
    fn gain(self) -> f32 {
        (f32::from(self.0) / f32::from(Self::MAX.0)).powi(3)
    }
}

pub struct Player {
    sink: Box<dyn AudioSink>,
    playback: Option<Playback>,
    /// What was heard of the last Track to stop playing, until taken.
    heard: Option<Heard>,
    volume: Volume,
}

struct Playback {
    decoder: Decoder,
    format: AudioFormat,
    /// Frames handed to the output so far.
    fed_frames: u64,
    /// Whether the decoder has nothing left.
    exhausted: bool,
    position: Position,
    /// Heard before the latest seek.
    heard_before_seek: Duration,
    /// Where the latest seek landed, or zero.
    seeked_to: Duration,
    pauses: u32,
    seeks: u32,
    /// The latest frames handed to the output, in mono. The output is fed
    /// ahead of what is heard, so this reaches back far enough to hold the
    /// window being heard.
    handed: VecDeque<f32>,
}

enum Position {
    /// Playing; `since` is when the Track would have started had it never
    /// been paused.
    Running {
        since: Instant,
    },
    Paused {
        at: Duration,
    },
}

impl Player {
    pub fn new(sink: Box<dyn AudioSink>) -> Self {
        Self {
            sink,
            playback: None,
            heard: None,
            volume: Volume::MAX,
        }
    }

    /// Plays `media` from its start, in place of whatever was playing, as
    /// far as it has arrived and on as the rest arrives.
    pub fn play(&mut self, media: Media, now: Instant) -> Result<(), PlayError> {
        self.end_playback(now);
        let decoder = Decoder::new(media).map_err(PlayError::Undecodable)?;
        let format = decoder.format();
        self.sink.begin(format).map_err(PlayError::Output)?;
        self.playback = Some(Playback {
            decoder,
            format,
            fed_frames: 0,
            exhausted: false,
            position: Position::Running { since: now },
            heard_before_seek: Duration::ZERO,
            seeked_to: Duration::ZERO,
            pauses: 0,
            seeks: 0,
            handed: VecDeque::new(),
        });
        self.update(now)
    }

    /// Feeds the output up to a little ahead of `now`, and lets go of the
    /// Track once it has been heard to its end. Called on every frame.
    pub fn update(&mut self, now: Instant) -> Result<(), PlayError> {
        let result = self.feed(now);
        if result.is_err() {
            self.end_playback(now);
        }
        result
    }

    fn feed(&mut self, now: Instant) -> Result<(), PlayError> {
        let Some(playback) = &mut self.playback else {
            return Ok(());
        };
        let Position::Running { since } = playback.position else {
            return Ok(());
        };
        let elapsed = now.saturating_duration_since(since);
        let channels = u64::from(playback.format.channels);
        let target = frames_in(elapsed + LEAD, playback.format.sample_rate);
        while !playback.exhausted && playback.fed_frames < target {
            let wanted = (target - playback.fed_frames) * channels;
            match playback
                .decoder
                .read(usize::try_from(wanted).unwrap_or(usize::MAX))
                .map_err(PlayError::Undecodable)?
            {
                Decoded::Over => playback.exhausted = true,
                Decoded::Waiting => {
                    playback.wait_for_media(now);
                    break;
                }
                Decoded::Samples(samples) => {
                    let gain = self.volume.gain();
                    let samples: Vec<f32> =
                        samples.into_iter().map(|sample| sample * gain).collect();
                    self.sink.play(&samples).map_err(PlayError::Output)?;
                    playback.fed_frames += samples.len() as u64 / channels;
                    playback.remember_handed(&samples);
                }
            }
        }
        if playback.exhausted && elapsed >= playback.fed_duration() {
            self.end_playback(now);
        }
        Ok(())
    }

    /// Moves playback to `target` into the Track, dropping what the output
    /// still holds. Seeking past the end ends the Track.
    pub fn seek(&mut self, target: Duration, now: Instant) -> Result<(), PlayError> {
        if let Some(playback) = &mut self.playback {
            playback.seeks += 1;
        }
        self.move_to(target, now)
    }

    fn move_to(&mut self, target: Duration, now: Instant) -> Result<(), PlayError> {
        let result = self.restart_at(target, now);
        if result.is_err() {
            self.end_playback(now);
        }
        result
    }

    fn restart_at(&mut self, target: Duration, now: Instant) -> Result<(), PlayError> {
        let Some(playback) = &mut self.playback else {
            return Ok(());
        };
        let frame = frames_in(target, playback.format.sample_rate);
        let within = playback
            .decoder
            .frames()
            .is_none_or(|frames| frame < frames)
            && playback
                .decoder
                .seek(frame)
                .map_err(PlayError::Undecodable)?;
        if !within {
            self.stop(now);
            return Ok(());
        }
        playback.heard_before_seek = playback.heard(now);
        playback.seeked_to = target;
        playback.fed_frames = frame;
        // The output drops what it held, so none of it will be heard.
        playback.handed.clear();
        playback.exhausted = false;
        self.sink
            .begin(playback.format)
            .map_err(PlayError::Output)?;
        playback.position = match playback.position {
            Position::Running { .. } => Position::Running {
                since: now - target,
            },
            Position::Paused { .. } => {
                // A new stream starts out playing.
                self.sink.pause();
                Position::Paused { at: target }
            }
        };
        self.feed(now)
    }

    pub fn volume(&self) -> Volume {
        self.volume
    }

    /// Takes effect at once: what the output holds at the old volume is
    /// played again at the new one.
    pub fn set_volume(&mut self, volume: Volume, now: Instant) -> Result<(), PlayError> {
        self.volume = volume;
        match self.progress(now) {
            Some(progress) => self.move_to(progress.elapsed, now),
            None => Ok(()),
        }
    }

    /// Pauses, or resumes where it was paused.
    pub fn toggle_pause(&mut self, now: Instant) {
        let Some(playback) = &mut self.playback else {
            return;
        };
        playback.position = match playback.position {
            Position::Running { .. } => {
                self.sink.pause();
                playback.pauses += 1;
                Position::Paused {
                    at: playback.elapsed(now),
                }
            }
            Position::Paused { at } => {
                self.sink.resume();
                Position::Running { since: now - at }
            }
        };
    }

    /// `None` when nothing is playing.
    pub fn progress(&self, now: Instant) -> Option<Progress> {
        self.playback.as_ref().map(|playback| Progress {
            elapsed: playback.elapsed(now),
            total: playback
                .decoder
                .frames()
                .map(|frames| duration_of(frames, playback.format.sample_rate)),
            paused: matches!(playback.position, Position::Paused { .. }),
        })
    }

    /// What is being heard at `now`; `None` when nothing is, as while paused.
    pub fn heard_audio(&self, now: Instant) -> Option<HeardAudio> {
        let playback = self.playback.as_ref()?;
        let Position::Running { .. } = playback.position else {
            return None;
        };
        let heard_frames =
            frames_in(playback.elapsed(now), playback.format.sample_rate).min(playback.fed_frames);
        let first_handed = playback.fed_frames - playback.handed.len() as u64;
        let end = usize::try_from(heard_frames.saturating_sub(first_handed)).unwrap_or(0);
        let start = end.saturating_sub(HEARD_WINDOW);
        Some(HeardAudio {
            samples: playback.handed.range(start..end).copied().collect(),
            sample_rate: playback.format.sample_rate,
            at: now,
        })
    }

    /// Stops the music, as when the player is closed or another Track is
    /// about to start.
    pub fn stop(&mut self, now: Instant) {
        self.end_playback(now);
        self.sink.stop();
    }

    /// What was heard of the last Track to stop playing, once: `None` if
    /// none has stopped since the last call.
    pub fn take_heard(&mut self) -> Option<Heard> {
        self.heard.take()
    }

    fn end_playback(&mut self, now: Instant) {
        if let Some(playback) = self.playback.take() {
            self.heard = Some(Heard {
                duration: playback.heard(now),
                pauses: playback.pauses,
                seeks: playback.seeks,
            });
        }
    }
}

impl Playback {
    fn elapsed(&self, now: Instant) -> Duration {
        let elapsed = match self.position {
            Position::Running { since } => now.saturating_duration_since(since),
            Position::Paused { at } => at,
        };
        if self.exhausted {
            elapsed.min(self.fed_duration())
        } else {
            elapsed
        }
    }

    /// What has not arrived cannot be heard: until it has, the Track stands
    /// still where the output runs dry.
    fn wait_for_media(&mut self, now: Instant) {
        let fed = self.fed_duration();
        if let Position::Running { since } = self.position
            && now.saturating_duration_since(since) > fed
        {
            self.position = Position::Running { since: now - fed };
        }
    }

    fn heard(&self, now: Instant) -> Duration {
        self.heard_before_seek + self.elapsed(now).saturating_sub(self.seeked_to)
    }

    fn remember_handed(&mut self, samples: &[f32]) {
        let channels = usize::from(self.format.channels);
        self.handed.extend(
            samples
                .chunks(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
        // Room for everything fed ahead of what is heard, however far a
        // packet overshoots, plus the window being heard.
        let kept = usize::try_from(2 * frames_in(LEAD, self.format.sample_rate))
            .unwrap_or(usize::MAX)
            + HEARD_WINDOW;
        let excess = self.handed.len().saturating_sub(kept);
        self.handed.drain(..excess);
    }

    fn fed_duration(&self) -> Duration {
        duration_of(self.fed_frames, self.format.sample_rate)
    }
}

fn frames_in(duration: Duration, sample_rate: u32) -> u64 {
    u64::try_from(duration.as_nanos() * u128::from(sample_rate) / 1_000_000_000).unwrap_or(u64::MAX)
}

fn duration_of(frames: u64, sample_rate: u32) -> Duration {
    Duration::from_secs_f64(frames as f64 / f64::from(sample_rate))
}
