//! The player: Queue, playback and audio output.

/// Where decoded audio goes. The real output is the sound card; tests capture
/// it in memory instead.
pub trait AudioSink: Send {
    /// Hands interleaved samples to the output.
    fn play(&mut self, samples: &[f32]);
    /// Silences the output and drops anything still buffered.
    fn stop(&mut self);
}

/// Throws audio away. Stands in for the sound card until audio output exists.
pub struct DiscardingSink;

impl AudioSink for DiscardingSink {
    fn play(&mut self, _samples: &[f32]) {}
    fn stop(&mut self) {}
}

pub struct Player {
    sink: Box<dyn AudioSink>,
}

impl Player {
    pub fn new(sink: Box<dyn AudioSink>) -> Self {
        Self { sink }
    }

    /// Stops the music for good, as when the player is closed.
    pub fn stop(&mut self) {
        self.sink.stop();
    }
}
