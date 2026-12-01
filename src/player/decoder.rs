//! Decodes a Track's media into samples, a packet at a time, while the rest
//! of it may still be arriving.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::{Error, SeekErrorKind};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Timestamp;

use super::AudioFormat;
use crate::media::Media;

/// How much media must have arrived past what the reader has taken before
/// it reads another packet, so that it does not run out partway through
/// one: well above the largest packet Deezer serves.
const READ_AHEAD: u64 = 32 * 1024;

/// What a read gives.
pub enum Decoded {
    /// Interleaved samples, never none.
    Samples(Vec<f32>),
    /// The media to decode next has not arrived yet.
    Waiting,
    /// The media is over.
    Over,
}

pub struct Decoder {
    media: Media,
    opened: Opened,
    format: AudioFormat,
    frames: Option<u64>,
    /// Samples of the last decoded packet, interleaved.
    pending: Vec<f32>,
    /// How many of `pending` have been read.
    read: usize,
    /// Samples still to drop after a seek: the media can only be entered
    /// at the start of a packet, which may come before where the seek
    /// should land.
    skip: usize,
    /// The frame the next packet starts at.
    next_frame: u64,
    /// Packets that end before this frame are passed over undecoded: where
    /// a seek lands in media still arriving, which cannot be searched
    /// through.
    pass_over_to: Option<u64>,
    /// The reader ran out of media partway through a packet, losing track
    /// of where it was: it is opened again at `next_frame` once more has
    /// arrived.
    interrupted: bool,
}

/// A reader of the media and its decoder.
struct Opened {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    /// How far into the media the reader has taken.
    taken: Arc<AtomicU64>,
}

impl Decoder {
    /// Fails if what has arrived of `media` does not start like audio this
    /// player can decode.
    pub fn new(media: Media) -> Result<Self, String> {
        let opened = Opened::open(&media)?;
        let track = opened
            .reader
            .tracks()
            .iter()
            .find(|track| track.id == opened.track_id)
            .ok_or("the media has no audio")?;
        let parameters = track
            .codec_params
            .as_ref()
            .and_then(|parameters| parameters.audio())
            .ok_or("the media has no audio")?;
        let sample_rate = parameters.sample_rate.ok_or("the sample rate is unknown")?;
        let channels = parameters
            .channels
            .as_ref()
            .map(|channels| channels.count())
            .ok_or("the channels are unknown")?;
        Ok(Self {
            frames: track.num_frames,
            format: AudioFormat {
                sample_rate,
                channels: u16::try_from(channels).map_err(|_| "too many channels")?,
            },
            media,
            opened,
            pending: Vec::new(),
            read: 0,
            skip: 0,
            next_frame: 0,
            pass_over_to: None,
            interrupted: false,
        })
    }

    pub fn format(&self) -> AudioFormat {
        self.format
    }

    /// How many frames the media holds, if it says.
    pub fn frames(&self) -> Option<u64> {
        self.frames
    }

    /// Makes the next read start at `frame`. Returns `false`, and moves
    /// nowhere, when the media ends before `frame`.
    pub fn seek(&mut self, frame: u64) -> Result<bool, String> {
        if self.interrupted {
            self.reopen()?;
        }
        self.pending.clear();
        self.read = 0;
        self.skip = 0;
        if !self.media.has_ended() {
            if frame < self.next_frame {
                self.reopen()?;
            }
            self.pass_over_to = Some(frame);
            return Ok(true);
        }
        let Ok(ts) = i64::try_from(frame) else {
            return Ok(false);
        };
        let seeked = match self.opened.reader.seek(
            SeekMode::Accurate,
            SeekTo::Timestamp {
                ts: Timestamp::new(ts),
                track_id: self.opened.track_id,
            },
        ) {
            Ok(seeked) => seeked,
            Err(Error::SeekError(SeekErrorKind::OutOfRange)) => return Ok(false),
            Err(error) => return Err(error.to_string()),
        };
        self.opened.decoder.reset();
        self.pass_over_to = None;
        self.next_frame = u64::try_from(seeked.actual_ts.get()).unwrap_or(0);
        let early_frames = seeked
            .required_ts
            .get()
            .saturating_sub(seeked.actual_ts.get());
        self.skip = usize::try_from(early_frames).map_err(|_| "the seek landed out of range")?
            * usize::from(self.format.channels);
        Ok(true)
    }

    /// Up to `max` interleaved samples.
    pub fn read(&mut self, max: usize) -> Result<Decoded, String> {
        while self.read == self.pending.len() {
            if !self.media.has_ended()
                && self.media.received() < self.opened.taken.load(Ordering::Relaxed) + READ_AHEAD
            {
                return Ok(Decoded::Waiting);
            }
            if self.interrupted {
                self.reopen()?;
            }
            let packet = match self.opened.reader.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(Decoded::Over),
                Err(_) if !self.media.has_ended() => {
                    self.interrupted = true;
                    return Ok(Decoded::Waiting);
                }
                Err(error) => return Err(error.to_string()),
            };
            if packet.track_id != self.opened.track_id {
                continue;
            }
            let first_frame = u64::try_from(packet.pts.get()).unwrap_or(0);
            self.next_frame = first_frame + packet.dur.get();
            if let Some(target) = self.pass_over_to {
                if self.next_frame <= target {
                    continue;
                }
                self.pass_over_to = None;
                self.opened.decoder.reset();
                self.skip = usize::try_from(target.saturating_sub(first_frame))
                    .map_err(|_| "the seek landed out of range")?
                    * usize::from(self.format.channels);
            }
            match self.opened.decoder.decode(&packet) {
                Ok(buffer) => {
                    self.pending.resize(buffer.samples_interleaved(), 0.0);
                    buffer.copy_to_slice_interleaved(&mut self.pending);
                    self.read = self.skip.min(self.pending.len());
                    self.skip -= self.read;
                }
                // A damaged packet costs a moment of silence, not the
                // whole Track.
                Err(Error::DecodeError(_)) => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        let end = self.pending.len().min(self.read + max);
        let samples = self.pending[self.read..end].to_vec();
        self.read = end;
        Ok(Decoded::Samples(samples))
    }

    /// Opens the media again from its start, to carry on where the last
    /// packet read ended, or where a seek is to land.
    fn reopen(&mut self) -> Result<(), String> {
        let resume_at = self.pass_over_to.unwrap_or(0).max(self.next_frame);
        self.opened = Opened::open(&self.media)?;
        self.pending.clear();
        self.read = 0;
        self.next_frame = 0;
        self.pass_over_to = Some(resume_at);
        self.interrupted = false;
        Ok(())
    }
}

impl Opened {
    fn open(media: &Media) -> Result<Self, String> {
        let taken = Arc::new(AtomicU64::new(0));
        let source = Source {
            media: media.clone(),
            position: 0,
            taken: taken.clone(),
        };
        let source = MediaSourceStream::new(Box::new(source), Default::default());
        let reader = symphonia::default::get_probe()
            .probe(
                &Hint::new(),
                source,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|error| error.to_string())?;
        let track = reader
            .default_track(TrackType::Audio)
            .ok_or("the media has no audio")?;
        let parameters = track
            .codec_params
            .as_ref()
            .and_then(|parameters| parameters.audio())
            .ok_or("the media has no audio")?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(parameters, &AudioDecoderOptions::default())
            .map_err(|error| error.to_string())?;
        Ok(Self {
            track_id: track.id,
            reader,
            decoder,
            taken,
        })
    }
}

/// The media as the reader takes it. Reading never waits for media still
/// arriving, as the player reads on the interface's thread: the decoder
/// holds off instead.
struct Source {
    media: Media,
    position: u64,
    taken: Arc<AtomicU64>,
}

impl Source {
    fn move_to(&mut self, position: u64) {
        self.position = position;
        self.taken.store(position, Ordering::Relaxed);
    }
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.media.read_at(self.position, buf)?;
        self.move_to(self.position + count as u64);
        Ok(count)
    }
}

impl Seek for Source {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let target = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => self
                .media
                .byte_len()
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::Unsupported,
                        "the media does not say how long it is",
                    )
                })?
                .checked_add_signed(delta),
        }
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the media",
            )
        })?;
        self.move_to(target);
        Ok(target)
    }
}

impl MediaSource for Source {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.media.byte_len()
    }
}
