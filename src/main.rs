use std::io;
use std::sync::Arc;
use std::time::Duration;

use odn::clock::SystemClock;
use odn::deezer::{Deezer, Endpoints};
use odn::player::{DiscardingSink, Player};
use odn::ui::{App, Services};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event;

/// How long to wait for input before drawing again.
const FRAME_INTERVAL: Duration = Duration::from_millis(50);

fn main() -> io::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let app = App::new(Services {
        clock: Arc::new(SystemClock),
        deezer: Deezer::new(Endpoints::production()),
        player: Player::new(Box::new(DiscardingSink)),
        runtime: runtime.handle().clone(),
    });
    // Also installs a panic hook that restores the terminal before the
    // panic message is printed.
    let terminal = ratatui::init();
    let result = run(terminal, app);
    ratatui::restore();
    result
}

fn run(mut terminal: DefaultTerminal, mut app: App) -> io::Result<()> {
    while !app.has_quit() {
        app.update();
        terminal.draw(|frame| app.render(frame))?;
        if event::poll(FRAME_INTERVAL)? {
            app.handle_event(event::read()?);
        }
    }
    Ok(())
}
