use std::io;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use odn::arl_store::{ARL_VARIABLE, ArlStore};
use odn::clock::SystemClock;
use odn::config::ConfigFile;
use odn::deezer::{Arl, Deezer, Endpoints, KeyFingerprint, StreamKeys, WebPlayer};
use odn::media_controls::{MediaControls, Mpris, Unavailable};
use odn::player::{Player, SoundCard};
use odn::search_cap::SearchTimesStore;
use odn::ui::{App, Services};
use odn::volume_store::VolumeStore;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste};
use ratatui::crossterm::execute;
use ratatui_image::picker::Picker;

/// Time between two frames: 120 a second, as fast as a high refresh rate
/// screen shows them, so that the Visualizer moves smoothly.
const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 120);

/// How long closing waits for Listens still on their way to Deezer.
const LISTEN_GRACE: Duration = Duration::from_secs(3);

const USAGE: &str = "Usage: odn [logout]";

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let command = arguments.next();
    if arguments.next().is_some() {
        eprintln!("odn: too many arguments\n{USAGE}");
        return ExitCode::from(2);
    }
    let result = match command {
        None => play(),
        Some(command) if command == "logout" => sign_out(),
        // The argument is not echoed: it could be an ARL pasted by mistake.
        Some(_) => {
            eprintln!("odn: unknown command\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("odn: {error}");
            ExitCode::FAILURE
        }
    }
}

fn play() -> io::Result<()> {
    // Asks the terminal which image protocol it speaks. Must run before the
    // interface reads input or switches screens, or the answer is lost. A
    // terminal that does not answer gets the half-block mosaic.
    let picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks());
    let config_file = ConfigFile::default_location()?;
    let config = config_file.load().map_err(|error| {
        io::Error::other(format!(
            "the configuration in {} is unusable: {error}",
            config_file.path().display()
        ))
    })?;
    let runtime = tokio::runtime::Runtime::new()?;
    let clock = Arc::new(SystemClock);
    let endpoints = Endpoints::production();
    let stream_keys = StreamKeys::new(
        Box::new(WebPlayer::new(&endpoints.private_api)),
        KeyFingerprint::production(),
        config.decryption_key,
    );
    // Without a session bus the player works the same, only without its
    // Media Controls, so there is nothing worth telling the Listener.
    let media_controls: Box<dyn MediaControls> = match Mpris::start(runtime.handle(), clock.clone())
    {
        Ok(mpris) => Box::new(mpris),
        Err(_) => Box::new(Unavailable),
    };
    let mut app = App::new(Services {
        clock: clock.clone(),
        deezer: Deezer::new(endpoints, clock, stream_keys).with_max_quality(config.max_quality),
        player: Player::new(Box::new(SoundCard::new())),
        runtime: runtime.handle().clone(),
        arl_store: ArlStore::default_location()?,
        environment_arl: std::env::var(ARL_VARIABLE)
            .ok()
            .and_then(|text| Arl::new(&text)),
        volume_store: VolumeStore::default_location()?,
        search_times_store: SearchTimesStore::default_location()?,
        config_path: config_file.path().to_owned(),
        picker,
        media_controls,
    });
    // Also installs a panic hook that restores the terminal before the
    // panic message is printed.
    let terminal = ratatui::init();
    // So that a pasted ARL arrives in one piece, and a line break copied
    // with it does not submit it.
    let result =
        execute!(io::stdout(), EnableBracketedPaste).and_then(|()| run(terminal, &mut app));
    let disabled = execute!(io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    finish_reporting_listens(&mut app);
    result.and(disabled)
}

/// Gives the Listen of the Track playing at quit time a moment to reach
/// Deezer, as the web player reports one when its page is closed.
fn finish_reporting_listens(app: &mut App) {
    let deadline = Instant::now() + LISTEN_GRACE;
    while app.is_reporting_listens() && Instant::now() < deadline {
        app.update();
        std::thread::sleep(FRAME_INTERVAL);
    }
}

fn run(mut terminal: DefaultTerminal, app: &mut App) -> io::Result<()> {
    let mut next_frame = Instant::now();
    while !app.has_quit() {
        app.update();
        terminal.draw(|frame| app.render(frame))?;
        // Paced from the previous frame rather than from the end of drawing,
        // so that drawing time does not lower the frame rate. A late frame
        // restarts the pace rather than being caught up in a burst.
        next_frame = (next_frame + FRAME_INTERVAL).max(Instant::now());
        while let Some(wait) = next_frame.checked_duration_since(Instant::now()) {
            if !event::poll(wait)? {
                break;
            }
            app.handle_event(event::read()?);
        }
    }
    Ok(())
}

/// Deletes the stored ARL, so that the next launch asks for one.
fn sign_out() -> io::Result<()> {
    let store = ArlStore::default_location()?;
    if store.delete()? {
        println!(
            "Signed out: deleted the ARL stored in {}.",
            store.path().display()
        );
    } else {
        println!("No ARL is stored in {}.", store.path().display());
    }
    if std::env::var_os(ARL_VARIABLE).is_some() {
        println!("{ARL_VARIABLE} is still set, so odn will keep signing in with it.");
    }
    Ok(())
}
