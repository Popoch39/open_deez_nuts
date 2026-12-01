//! The real audio output, through cpal.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use super::{AudioFormat, AudioSink, OutputError};

/// Plays through the default output device. The device is opened when the
/// first Track begins, so the player starts even without one.
pub struct SoundCard {
    buffer: Arc<Mutex<Buffer>>,
    output: Option<Output>,
}

#[derive(Default)]
struct Buffer {
    samples: VecDeque<f32>,
    paused: bool,
    /// What went wrong in the output stream, reported at the next `play`.
    failure: Option<String>,
}

struct Output {
    format: AudioFormat,
    /// Dropping it ends the thread that holds the stream, which closes it.
    _close: mpsc::Sender<()>,
}

impl SoundCard {
    pub fn new() -> Self {
        Self {
            buffer: Arc::new(Mutex::new(Buffer::default())),
            output: None,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Buffer> {
        lock(&self.buffer)
    }
}

impl Default for SoundCard {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSink for SoundCard {
    fn begin(&mut self, format: AudioFormat) -> Result<(), OutputError> {
        *self.lock() = Buffer::default();
        if self
            .output
            .as_ref()
            .is_some_and(|output| output.format == format)
        {
            return Ok(());
        }
        self.output = None;
        self.output = Some(open(format, self.buffer.clone())?);
        Ok(())
    }

    fn play(&mut self, samples: &[f32]) -> Result<(), OutputError> {
        let mut buffer = self.lock();
        if let Some(failure) = buffer.failure.take() {
            return Err(OutputError::new(failure));
        }
        buffer.samples.extend(samples);
        Ok(())
    }

    fn pause(&mut self) {
        self.lock().paused = true;
    }

    fn resume(&mut self) {
        self.lock().paused = false;
    }

    fn stop(&mut self) {
        self.output = None;
        *self.lock() = Buffer::default();
    }
}

fn lock(buffer: &Mutex<Buffer>) -> MutexGuard<'_, Buffer> {
    buffer.lock().expect("audio buffer lock poisoned")
}

/// Opens a stream on its own thread: a cpal stream may not be sent between
/// threads, and this one must live as long as the `Output`.
fn open(format: AudioFormat, buffer: Arc<Mutex<Buffer>>) -> Result<Output, OutputError> {
    let (opened, is_open) = mpsc::channel();
    let (close, closed) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("odn-audio".to_owned())
        .spawn(move || match start_stream(format, buffer) {
            Ok(stream) => {
                // `open` waits for this message, so it cannot be lost.
                let _ = opened.send(Ok(()));
                // Returns once the sender is dropped, which is the signal to
                // close.
                let _ = closed.recv();
                drop(stream);
            }
            Err(error) => {
                let _ = opened.send(Err(error));
            }
        })
        .map_err(|error| OutputError::new(format!("cannot start the audio thread: {error}")))?;
    is_open
        .recv()
        .map_err(|_| OutputError::new("the audio thread ended unexpectedly"))??;
    Ok(Output {
        format,
        _close: close,
    })
}

fn start_stream(
    format: AudioFormat,
    buffer: Arc<Mutex<Buffer>>,
) -> Result<cpal::Stream, OutputError> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| OutputError::new("there is no audio output device"))?;
    let range = device
        .supported_output_configs()
        .map_err(|error| OutputError::new(error.to_string()))?
        .filter(|range| {
            range.channels() == format.channels
                && range.min_sample_rate() <= format.sample_rate
                && format.sample_rate <= range.max_sample_rate()
        })
        .max_by_key(|range| range.sample_format() == SampleFormat::F32)
        .ok_or_else(|| {
            OutputError::new(format!(
                "the audio output cannot play {} Hz with {} channels",
                format.sample_rate, format.channels
            ))
        })?;
    let config = range.with_sample_rate(format.sample_rate);
    let stream_config = config.config();
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, stream_config, buffer),
        SampleFormat::I16 => build::<i16>(&device, stream_config, buffer),
        SampleFormat::I32 => build::<i32>(&device, stream_config, buffer),
        other => Err(OutputError::new(format!(
            "the audio output wants {other} samples"
        ))),
    }?;
    stream
        .play()
        .map_err(|error| OutputError::new(error.to_string()))?;
    Ok(stream)
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    buffer: Arc<Mutex<Buffer>>,
) -> Result<cpal::Stream, OutputError>
where
    T: SizedSample + FromSample<f32>,
{
    let failures = buffer.clone();
    device
        .build_output_stream(
            config,
            move |output: &mut [T], _| {
                let mut buffer = lock(&buffer);
                if buffer.paused {
                    output.fill(T::EQUILIBRIUM);
                    return;
                }
                for sample in output {
                    *sample = T::from_sample(buffer.samples.pop_front().unwrap_or(0.0));
                }
            },
            move |error| lock(&failures).failure = Some(error.to_string()),
            None,
        )
        .map_err(|error| OutputError::new(error.to_string()))
}
