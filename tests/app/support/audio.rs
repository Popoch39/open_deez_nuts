use std::sync::{Arc, Mutex};

use odn::player::{AudioFormat, AudioSink, OutputError};

/// Captures what the player sends to the audio output. Clones share the same
/// capture, so the harness keeps one while the player owns another.
#[derive(Clone, Default)]
pub struct MemorySink {
    capture: Arc<Mutex<Capture>>,
}

#[derive(Default)]
struct Capture {
    format: Option<AudioFormat>,
    samples: Vec<f32>,
    paused: bool,
    stopped: bool,
}

impl MemorySink {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every sample handed to the output since the last Track began.
    pub fn samples(&self) -> Vec<f32> {
        self.lock().samples.clone()
    }

    pub fn format(&self) -> Option<AudioFormat> {
        self.lock().format
    }

    pub fn is_paused(&self) -> bool {
        self.lock().paused
    }

    pub fn is_stopped(&self) -> bool {
        self.lock().stopped
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Capture> {
        self.capture.lock().expect("audio capture lock poisoned")
    }
}

impl AudioSink for MemorySink {
    fn begin(&mut self, format: AudioFormat) -> Result<(), OutputError> {
        *self.lock() = Capture {
            format: Some(format),
            ..Capture::default()
        };
        Ok(())
    }

    fn play(&mut self, samples: &[f32]) -> Result<(), OutputError> {
        self.lock().samples.extend_from_slice(samples);
        Ok(())
    }

    fn pause(&mut self) {
        self.lock().paused = true;
    }

    fn resume(&mut self) {
        self.lock().paused = false;
    }

    fn stop(&mut self) {
        self.lock().stopped = true;
    }
}
