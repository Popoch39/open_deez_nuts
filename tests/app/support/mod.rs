//! Headless harness: drives the real application with key events and an
//! injected clock, and reads what it rendered from an in-memory terminal.
//! Only two things are replaced: Deezer answers from recorded fixtures, and
//! audio goes to an in-memory sink.

mod audio;
mod clock;
mod deezer;

use std::sync::Arc;
use std::time::{Duration, Instant};

use odn::deezer::Deezer;
use odn::player::Player;
use odn::ui::{App, Services};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Cell;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

pub use audio::MemorySink;
pub use clock::ManualClock;
pub use deezer::{FixtureServer, RecordedRequest, Upstream};

pub const DEFAULT_WIDTH: u16 = 100;
pub const DEFAULT_HEIGHT: u16 = 30;

/// How long the application may take to settle before a test gives up on
/// it; only reached when something is broken.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Harness {
    app: App,
    terminal: Terminal<TestBackend>,
    clock: Arc<ManualClock>,
    audio: MemorySink,
    deezer: FixtureServer,
    // Declared last so that the App, which spawns onto it, is dropped first.
    _runtime: tokio::runtime::Runtime,
}

impl Harness {
    pub fn launch() -> Self {
        Self::launch_with_size(DEFAULT_WIDTH, DEFAULT_HEIGHT)
    }

    pub fn launch_with_size(width: u16, height: u16) -> Self {
        let clock = Arc::new(ManualClock::new());
        let audio = MemorySink::new();
        let deezer = FixtureServer::start();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("application runtime");
        let app = App::new(Services {
            clock: clock.clone(),
            deezer: Deezer::new(deezer.endpoints(), clock.clone()),
            player: Player::new(Box::new(audio.clone())),
            runtime: runtime.handle().clone(),
        });
        let terminal = Terminal::new(TestBackend::new(width, height))
            .expect("the in-memory terminal cannot fail to open");
        let mut harness = Self {
            app,
            terminal,
            clock,
            audio,
            deezer,
            _runtime: runtime,
        };
        harness.settle();
        harness
    }

    pub fn press(&mut self, code: KeyCode) {
        self.press_with(code, KeyModifiers::NONE);
    }

    pub fn press_with(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.app
            .handle_event(Event::Key(KeyEvent::new(code, modifiers)));
        self.settle();
    }

    pub fn advance(&mut self, by: Duration) {
        self.clock.advance(by);
        self.settle();
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.terminal.backend_mut().resize(width, height);
        self.app.handle_event(Event::Resize(width, height));
        self.render();
    }

    /// The rendered screen, one line of text per terminal row.
    pub fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        let width = buffer.area.width as usize;
        buffer
            .content
            .chunks(width)
            .map(|row| row.iter().map(Cell::symbol).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn cell(&self, x: u16, y: u16) -> &Cell {
        &self.terminal.backend().buffer()[(x, y)]
    }

    pub fn has_quit(&self) -> bool {
        self.app.has_quit()
    }

    pub fn audio(&self) -> &MemorySink {
        &self.audio
    }

    pub fn deezer(&self) -> &FixtureServer {
        &self.deezer
    }

    /// Lets the application finish all the work it can, then renders. Every
    /// request it has sent must have been answered and applied, except those
    /// the fixture server is holding back on purpose.
    fn settle(&mut self) {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        loop {
            self.app.update();
            if self.app.in_flight_requests() == self.deezer.held_requests() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the application did not settle: {} requests in flight, {} held",
                self.app.in_flight_requests(),
                self.deezer.held_requests()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        self.render();
    }

    fn render(&mut self) {
        let app = &self.app;
        self.terminal
            .draw(|frame| app.render(frame))
            .expect("the in-memory terminal cannot fail to draw");
    }
}
