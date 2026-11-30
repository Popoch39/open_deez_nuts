use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph, Wrap};

use super::search_popup::{KeyOutcome, SearchId, SearchPopup};
use super::sign_in_screen::{ArlSource, SignInScreen};
use super::{footer, playback_screen, theme};
use crate::arl_store::ArlStore;
use crate::clock::Clock;
use crate::deezer::{self, Arl, Deezer, SignInError, Track};
use crate::player::Player;

/// Everything the application talks to outside itself. The binary wires the
/// real ones; the test harness swaps in fixtures.
pub struct Services {
    pub clock: Arc<dyn Clock>,
    pub deezer: Deezer,
    pub player: Player,
    /// Runs the requests to Deezer, so that the interface never waits on
    /// the network.
    pub runtime: tokio::runtime::Handle,
    pub arl_store: ArlStore,
    /// An ARL supplied for this launch only; used instead of the stored one.
    pub environment_arl: Option<Arl>,
}

/// Work finished in the background, waiting to be applied to the
/// interface.
enum Completion {
    Search(SearchId, Result<Vec<Track>, deezer::Error>),
    SignIn(Result<(), SignInError>),
}

enum Account {
    SignedOut(SignInScreen),
    SignedIn,
}

/// Below this, the playback screen cannot be laid out without overlapping.
const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;

pub struct App {
    services: Services,
    account: Account,
    search: SearchPopup,
    completions: (Sender<Completion>, Receiver<Completion>),
    in_flight_requests: usize,
    quit: bool,
}

impl App {
    pub fn new(mut services: Services) -> Self {
        let now = services.clock.now();
        let sign_in = match services.environment_arl.take() {
            Some(arl) => SignInScreen::checking(arl, ArlSource::Environment, now),
            None => match services.arl_store.load() {
                Ok(Some(arl)) => SignInScreen::checking(arl, ArlSource::Stored, now),
                Ok(None) => SignInScreen::new(),
                Err(error) => SignInScreen::with_problem(format!(
                    "Could not read the stored ARL in {}: {error}",
                    services.arl_store.path().display()
                )),
            },
        };
        Self {
            services,
            account: Account::SignedOut(sign_in),
            search: SearchPopup::new(),
            completions: channel(),
            in_flight_requests: 0,
            quit: false,
        }
    }

    pub fn handle_event(&mut self, event: Event) {
        // Resizes need no handling: every frame is laid out from the
        // terminal's current size.
        let key = match event {
            Event::Key(key) => key,
            Event::Paste(text) => {
                if let Account::SignedOut(sign_in) = &mut self.account {
                    sign_in.paste(&text);
                }
                return;
            }
            _ => return,
        };
        if key.kind != KeyEventKind::Press {
            return;
        }
        // Raw mode turns Ctrl+C into a key press instead of a signal, and
        // it must quit from anywhere, even while typing a search.
        if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
            self.quit();
            return;
        }
        if let Account::SignedOut(sign_in) = &mut self.account {
            sign_in.handle_key(key, self.services.clock.now());
            return;
        }
        if self.search.is_open()
            && self.search.handle_key(key, self.services.clock.now()) == KeyOutcome::Handled
        {
            return;
        }
        if key.modifiers.is_empty() {
            match key.code {
                KeyCode::Char('q') => self.quit(),
                KeyCode::Char('/') => self.search.open(),
                _ => {}
            }
        }
    }

    /// Applies the background work that has finished and starts the work
    /// that has become due. Called on every frame.
    pub fn update(&mut self) {
        while let Ok(completion) = self.completions.1.try_recv() {
            self.in_flight_requests -= 1;
            match completion {
                Completion::Search(search, result) => self.search.receive(search, result),
                Completion::SignIn(verdict) => self.sign_in_finished(verdict),
            }
        }
        let now = self.services.clock.now();
        self.start_due_sign_in(now);
        if let Some(query) = self.search.due_search(now) {
            match self.services.deezer.search_tracks(query) {
                Ok(request) => {
                    let search = self.search.search_sent();
                    self.spawn(async move { Completion::Search(search, request.await) });
                }
                Err(limited) => self.search.search_postponed(now + limited.retry_after),
            }
        }
    }

    fn start_due_sign_in(&mut self, now: Instant) {
        let Account::SignedOut(sign_in) = &mut self.account else {
            return;
        };
        let Some(arl) = sign_in.due_check(now) else {
            return;
        };
        match self.services.deezer.sign_in(arl) {
            Ok(request) => {
                sign_in.check_sent();
                self.spawn(async move { Completion::SignIn(request.await) });
            }
            Err(limited) => sign_in.check_postponed(now + limited.retry_after),
        }
    }

    fn sign_in_finished(&mut self, verdict: Result<(), SignInError>) {
        let Account::SignedOut(sign_in) = &mut self.account else {
            return;
        };
        let Some(accepted) = sign_in.finish(verdict) else {
            return;
        };
        if accepted.source == ArlSource::Pasted
            && let Err(error) = self.services.arl_store.save(&accepted.arl)
        {
            *sign_in = SignInScreen::with_problem(format!(
                "Deezer accepted the ARL, but it could not be saved in {}: {error}",
                self.services.arl_store.path().display()
            ));
            return;
        }
        self.account = Account::SignedIn;
    }

    /// Requests sent to Deezer whose response has not been applied yet.
    pub fn in_flight_requests(&self) -> usize {
        self.in_flight_requests
    }

    fn spawn(&mut self, work: impl Future<Output = Completion> + Send + 'static) {
        let completions = self.completions.0.clone();
        self.in_flight_requests += 1;
        self.services.runtime.spawn(async move {
            // The receiver only goes away with the App, when nobody is left
            // to show the result to.
            let _ = completions.send(work.await);
        });
    }

    fn quit(&mut self) {
        self.services.player.stop();
        self.quit = true;
    }

    pub fn has_quit(&self) -> bool {
        self.quit
    }

    pub fn render(&self, frame: &mut Frame) {
        let area = frame.area();
        frame.render_widget(Block::new().style(theme::base()), area);
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            render_too_small(frame, area);
            return;
        }
        let [main, footer_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
        if let Account::SignedOut(sign_in) = &self.account {
            sign_in.render(frame, main);
            footer::render(frame, footer_area, &footer::sign_in_keys());
            return;
        }
        playback_screen::render(frame, main);
        let key_hints = if self.search.is_open() {
            self.search.render(frame, main);
            self.search.key_hints()
        } else {
            footer::playback_keys()
        };
        footer::render(frame, footer_area, &key_hints);
    }
}

fn render_too_small(frame: &mut Frame, area: Rect) {
    let message = Paragraph::new(vec![
        Line::styled("Terminal too small", theme::title(theme::RED)),
        Line::styled(
            format!(
                "Resize to at least {MIN_WIDTH}×{MIN_HEIGHT} (now {}×{})",
                area.width, area.height
            ),
            theme::dimmed(),
        ),
    ])
    .centered()
    .wrap(Wrap { trim: true });
    let [middle] = Layout::vertical([Constraint::Length(3)])
        .flex(Flex::Center)
        .areas(area);
    frame.render_widget(message, middle);
}
