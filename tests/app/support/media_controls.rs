use std::sync::{Arc, Mutex};

use odn::media_controls::{Command, MediaControls, Position, State};

/// Stands in for the desktop's Media Controls. Clones share the same
/// desktop, so the harness keeps one while the application owns another.
#[derive(Clone, Default)]
pub struct DesktopControls {
    desktop: Arc<Mutex<Desktop>>,
}

#[derive(Default)]
struct Desktop {
    commands: Vec<Command>,
    shown: Option<(State, Position)>,
    seeks: Vec<Position>,
}

impl DesktopControls {
    pub fn new() -> Self {
        Self::default()
    }

    /// The Listener uses a Media Control, such as a media key.
    pub fn send(&self, command: Command) {
        self.lock().commands.push(command);
    }

    /// What the desktop shows of the player, and the position last shown.
    pub fn shown(&self) -> Option<(State, Position)> {
        self.lock().shown.clone()
    }

    /// Every jump within a Track the desktop was told of, oldest first.
    pub fn seeks(&self) -> Vec<Position> {
        self.lock().seeks.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Desktop> {
        self.desktop.lock().expect("desktop lock poisoned")
    }
}

impl MediaControls for DesktopControls {
    fn take_commands(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.lock().commands)
    }

    fn show(&mut self, state: &State, position: Position) {
        self.lock().shown = Some((state.clone(), position));
    }

    fn seeked(&mut self, position: Position) {
        self.lock().seeks.push(position);
    }
}
