use std::sync::{Arc, Mutex};

use odn::player::AudioSink;

/// Captures what the player sends to the audio output. Clones share the same
/// capture, so the harness keeps one while the player owns another.
#[derive(Clone, Default)]
pub struct MemorySink {
    capture: Arc<Mutex<Capture>>,
}

#[derive(Default)]
struct Capture {
    samples: Vec<f32>,
    stopped: bool,
}

impl MemorySink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn samples(&self) -> Vec<f32> {
        self.lock().samples.clone()
    }

    pub fn is_stopped(&self) -> bool {
        self.lock().stopped
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Capture> {
        self.capture.lock().expect("audio capture lock poisoned")
    }
}

impl AudioSink for MemorySink {
    fn play(&mut self, samples: &[f32]) {
        let mut capture = self.lock();
        capture.stopped = false;
        capture.samples.extend_from_slice(samples);
    }

    fn stop(&mut self) {
        self.lock().stopped = true;
    }
}
