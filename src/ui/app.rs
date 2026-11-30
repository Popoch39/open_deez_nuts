use std::sync::Arc;

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph, Wrap};

use super::search_popup::SearchPopup;
use super::{footer, playback_screen, theme};
use crate::clock::Clock;
use crate::deezer::Endpoints;
use crate::player::Player;

/// Everything the application talks to outside itself. The binary wires the
/// real ones; the test harness swaps in fixtures.
pub struct Services {
    pub clock: Arc<dyn Clock>,
    pub deezer: Endpoints,
    pub player: Player,
}

/// Below this, the playback screen cannot be laid out without overlapping.
const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;

pub struct App {
    services: Services,
    search: SearchPopup,
    quit: bool,
}

impl App {
    pub fn new(services: Services) -> Self {
        Self {
            services,
            search: SearchPopup::new(),
            quit: false,
        }
    }

    pub fn handle_event(&mut self, event: Event) {
        // Resizes need no handling: every frame is laid out from the
        // terminal's current size.
        let Event::Key(key) = event else {
            return;
        };
        if key.kind != KeyEventKind::Press {
            return;
        }
        // Raw mode turns Ctrl+C into a key press instead of a signal, and
        // it must quit from anywhere, even while typing a search.
        if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
            self.quit();
        } else if self.search.is_open() {
            self.search.handle_key(key);
        } else if key.modifiers.is_empty() {
            match key.code {
                KeyCode::Char('q') => self.quit(),
                KeyCode::Char('/') => self.search.open(),
                _ => {}
            }
        }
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
        playback_screen::render(frame, main);
        if self.search.is_open() {
            self.search.render(frame, main);
        }
        footer::render(frame, footer_area, &footer::playback_keys());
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
