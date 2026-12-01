//! Decodes media held in memory into samples, a packet at a time.

use std::io::Cursor;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::{Error, SeekErrorKind};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Timestamp;

use super::AudioFormat;

pub struct Decoder {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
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
}

impl Decoder {
    pub fn new(media: Vec<u8>) -> Result<Self, String> {
        let source = MediaSourceStream::new(Box::new(Cursor::new(media)), Default::default());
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
        let sample_rate = parameters.sample_rate.ok_or("the sample rate is unknown")?;
        let channels = parameters
            .channels
            .as_ref()
            .map(|channels| channels.count())
            .ok_or("the channels are unknown")?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(parameters, &AudioDecoderOptions::default())
            .map_err(|error| error.to_string())?;
        Ok(Self {
            track_id: track.id,
            frames: track.num_frames,
            format: AudioFormat {
                sample_rate,
                channels: u16::try_from(channels).map_err(|_| "too many channels")?,
            },
            reader,
            decoder,
            pending: Vec::new(),
            read: 0,
            skip: 0,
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
        let Ok(ts) = i64::try_from(frame) else {
            return Ok(false);
        };
        let seeked = match self.reader.seek(
            SeekMode::Accurate,
            SeekTo::Timestamp {
                ts: Timestamp::new(ts),
                track_id: self.track_id,
            },
        ) {
            Ok(seeked) => seeked,
            Err(Error::SeekError(SeekErrorKind::OutOfRange)) => return Ok(false),
            Err(error) => return Err(error.to_string()),
        };
        self.decoder.reset();
        self.pending.clear();
        self.read = 0;
        let early_frames = seeked
            .required_ts
            .get()
            .saturating_sub(seeked.actual_ts.get());
        self.skip = usize::try_from(early_frames).map_err(|_| "the seek landed out of range")?
            * usize::from(self.format.channels);
        Ok(true)
    }

    /// Up to `max` interleaved samples; none once the media is over.
    pub fn read(&mut self, max: usize) -> Result<Vec<f32>, String> {
        while self.read == self.pending.len() {
            let Some(packet) = self
                .reader
                .next_packet()
                .map_err(|error| error.to_string())?
            else {
                return Ok(Vec::new());
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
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
        Ok(samples)
    }
}
