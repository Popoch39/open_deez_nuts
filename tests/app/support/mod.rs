//! Headless harness: drives the real application with key events and an
//! injected clock, and reads what it rendered from an in-memory terminal.
//! Only two things are replaced: Deezer answers from recorded fixtures, and
//! audio goes to an in-memory sink.

mod audio;
mod clock;
mod deezer;
mod media;
mod media_controls;
mod temp_dir;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use odn::arl_store::ArlStore;
use odn::config::ConfigFile;
use odn::deezer::{Arl, Deezer, KeyFingerprint, KeySource, StreamKeys, Timeouts, WebPlayer};
use odn::media_controls::Command;
use odn::player::Player;
use odn::search_cap::SearchTimesStore;
use odn::ui::{App, Services};
use odn::volume_store::VolumeStore;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Cell;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui_image::picker::Picker;

pub use audio::MemorySink;
pub use clock::{CLOCK_START_UNIX_SECONDS, ManualClock};
pub use deezer::{FixtureServer, RecordedRequest, Upstream, read_fixture};
pub use media::{
    CHANNELS, MP3_SAMPLE_RATE, SAMPLE_RATE, SyntheticMedia, WebPlayerKey, synthetic_media,
    synthetic_media_of, synthetic_mp3,
};
pub use media_controls::DesktopControls;
pub use temp_dir::TempDir;

pub const DEFAULT_WIDTH: u16 = 100;
pub const DEFAULT_HEIGHT: u16 = 30;

/// A made-up ARL: tests never hold a real one.
pub const TEST_ARL: &str = "0123456789abcdef0123456789abcdef0123456789abcdefTESTARL";

/// The account call that checks an ARL, as the Deezer layer sends it.
pub const ACCOUNT_CALL: &str =
    "/ajax/gw-light.php?method=deezer.getUserData&input=3&api_version=1.0&api_token=";

/// Recorded answers to [`ACCOUNT_CALL`].
pub const PAID_ACCOUNT: &str = "private_api/account_paid.json";
pub const FREE_ACCOUNT: &str = "private_api/account_free_derived.json";
pub const REJECTED_ARL: &str = "private_api/account_rejected.json";

/// The gateway call that reads the Listener's Favorites, made once signed in.
pub const FAVORITE_IDS_CALL: &str = "/ajax/gw-light.php?method=song.getFavoriteIds&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";

/// The recorded answer to [`FAVORITE_IDS_CALL`].
pub const FAVORITE_IDS: &str = "private_api/song_get_favorite_ids.json";

/// The session cookie Deezer sets in answer to the account call.
pub const SESSION_COOKIE: &str = "sid=FAKE_SID";

/// How the application is started: what it finds on the machine and how
/// Deezer answers its account call.
pub struct Launch {
    width: u16,
    height: u16,
    data_dir: TempDir,
    stored_arl: Option<&'static str>,
    environment_arl: Option<&'static str>,
    account: Option<&'static str>,
    /// How Deezer answers the call for the Favorites.
    favorite_ids: Vec<u8>,
    web_player_key: WebPlayerKey,
    /// Whether the key comes from the real web player code instead.
    web_player_served: bool,
    config_dir: TempDir,
    config: Option<&'static str>,
    timeouts: Timeouts,
    /// How far the clock already is past its start.
    later: Duration,
}

impl Launch {
    /// Nothing stored, nothing in the environment, and no answer to the
    /// account call.
    pub fn signed_out() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            data_dir: TempDir::new(),
            stored_arl: None,
            environment_arl: None,
            account: None,
            favorite_ids: read_fixture(FAVORITE_IDS),
            web_player_key: WebPlayerKey::Test,
            web_player_served: false,
            config_dir: TempDir::new(),
            config: None,
            timeouts: Timeouts::default(),
            later: Duration::ZERO,
        }
    }

    /// Starts `by` after the clock's usual start, as a relaunch does after
    /// an earlier launch has run for that long.
    pub fn later(self, by: Duration) -> Self {
        Self { later: by, ..self }
    }

    /// The HTTP client gives up on Deezer after these.
    pub fn timeouts(self, timeouts: Timeouts) -> Self {
        Self { timeouts, ..self }
    }

    /// Signed in with a stored ARL of a paid account, as [`Harness::launch`].
    pub fn signed_in() -> Self {
        Self::signed_out()
            .stored_arl(TEST_ARL)
            .account(PAID_ACCOUNT)
    }

    /// What the web player hands out as the stream key.
    pub fn web_player_key(self, web_player_key: WebPlayerKey) -> Self {
        Self {
            web_player_key,
            ..self
        }
    }

    /// The key is retrieved by the real web player code, from a page and a
    /// script holding the test key that the fixture server stands in for.
    pub fn web_player_served(self) -> Self {
        Self {
            web_player_served: true,
            ..self
        }
    }

    /// The configuration file holds `text`.
    pub fn config(self, text: &'static str) -> Self {
        Self {
            config: Some(text),
            ..self
        }
    }

    pub fn size(self, width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            ..self
        }
    }

    /// Starts with the data left by an earlier launch.
    pub fn data_dir(self, data_dir: TempDir) -> Self {
        Self { data_dir, ..self }
    }

    pub fn stored_arl(self, arl: &'static str) -> Self {
        Self {
            stored_arl: Some(arl),
            ..self
        }
    }

    pub fn environment_arl(self, arl: &'static str) -> Self {
        Self {
            environment_arl: Some(arl),
            ..self
        }
    }

    /// Deezer answers the account call with this recorded response.
    pub fn account(self, fixture: &'static str) -> Self {
        Self {
            account: Some(fixture),
            ..self
        }
    }

    /// Deezer answers the call for the Favorites with `body` instead of
    /// the recorded Favorites.
    pub fn favorite_ids(self, body: Vec<u8>) -> Self {
        Self {
            favorite_ids: body,
            ..self
        }
    }

    pub fn start(self) -> Harness {
        let clock = Arc::new(ManualClock::new());
        clock.advance(self.later);
        let audio = MemorySink::new();
        let desktop = DesktopControls::new();
        let deezer = FixtureServer::start();
        if let Some(fixture) = self.account {
            deezer.serve_with_cookie(
                Upstream::PrivateApi,
                "POST",
                ACCOUNT_CALL,
                fixture,
                &format!("{SESSION_COOKIE}; path=/; domain=.deezer.com"),
            );
        }
        deezer.serve_body(
            Upstream::PrivateApi,
            "POST",
            FAVORITE_IDS_CALL,
            self.favorite_ids,
        );
        let config_file = ConfigFile::in_config_home(self.config_dir.path());
        if let Some(text) = self.config {
            let path = config_file.path();
            std::fs::create_dir_all(path.parent().expect("the file is in a directory"))
                .expect("the configuration directory is created");
            std::fs::write(path, text).expect("the configuration is written");
        }
        let config = config_file.load().expect("a valid test configuration");
        let arl_store = ArlStore::in_data_home(self.data_dir.path());
        if let Some(arl) = self.stored_arl {
            arl_store
                .save(&Arl::new(arl).expect("a well-formed test ARL"))
                .expect("the test ARL is stored");
        }
        let key_source: Box<dyn KeySource> = if self.web_player_served {
            serve_web_player(&deezer);
            Box::new(WebPlayer::new(&deezer.endpoints().private_api))
        } else {
            Box::new(self.web_player_key)
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("application runtime");
        let app = App::new(Services {
            clock: clock.clone(),
            deezer: Deezer::with_timeouts(
                deezer.endpoints(),
                self.timeouts,
                clock.clone(),
                StreamKeys::new(
                    key_source,
                    KeyFingerprint::from_hex(media::TEST_KEY_FINGERPRINT)
                        .expect("a valid fingerprint"),
                    config.decryption_key,
                ),
            )
            .with_max_quality(config.max_quality),
            player: Player::new(Box::new(audio.clone())),
            runtime: runtime.handle().clone(),
            arl_store,
            environment_arl: self
                .environment_arl
                .map(|arl| Arl::new(arl).expect("a well-formed test ARL")),
            volume_store: VolumeStore::in_data_home(self.data_dir.path()),
            search_times_store: SearchTimesStore::in_data_home(self.data_dir.path()),
            config_path: config_file.path().to_owned(),
            // Real image protocols cannot be read back from an in-memory
            // terminal; the mosaic can, cell by cell.
            picker: Picker::halfblocks(),
            media_controls: Box::new(desktop.clone()),
        });
        let terminal = Terminal::new(TestBackend::new(self.width, self.height))
            .expect("the in-memory terminal cannot fail to open");
        let mut harness = Harness {
            app,
            terminal,
            clock,
            audio,
            desktop,
            deezer,
            data_dir: self.data_dir,
            config_dir: self.config_dir,
            _runtime: runtime,
        };
        harness.settle();
        harness
    }
}

/// Where the web player's page and script stand on the private API.
const WEB_PLAYER_PAGE: &str = "/en/channels/explore";
const WEB_PLAYER_SCRIPT: &str = "/js/app-web.test.js";

fn serve_web_player(deezer: &FixtureServer) {
    let script_url = format!("{}{WEB_PLAYER_SCRIPT}", deezer.endpoints().private_api);
    deezer.serve_body(
        Upstream::PrivateApi,
        "GET",
        WEB_PLAYER_PAGE,
        format!("<script src=\"{script_url}\"></script>").into_bytes(),
    );
    deezer.serve_body(
        Upstream::PrivateApi,
        "GET",
        WEB_PLAYER_SCRIPT,
        media::web_player_script().into_bytes(),
    );
}

/// How long the application may take to settle before a test gives up on
/// it; only reached when something is broken.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Harness {
    app: App,
    terminal: Terminal<TestBackend>,
    clock: Arc<ManualClock>,
    audio: MemorySink,
    desktop: DesktopControls,
    deezer: FixtureServer,
    data_dir: TempDir,
    config_dir: TempDir,
    // Declared last so that the App, which spawns onto it, is dropped first.
    _runtime: tokio::runtime::Runtime,
}

impl Harness {
    /// Signed in with a stored ARL of a paid account.
    pub fn launch() -> Self {
        Self::launch_with_size(DEFAULT_WIDTH, DEFAULT_HEIGHT)
    }

    pub fn launch_with_size(width: u16, height: u16) -> Self {
        Launch::signed_in().size(width, height).start()
    }

    pub fn press(&mut self, code: KeyCode) {
        self.press_with(code, KeyModifiers::NONE);
    }

    pub fn press_with(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.app
            .handle_event(Event::Key(KeyEvent::new(code, modifiers)));
        self.settle();
    }

    /// The Listener uses a Media Control of the desktop, such as a media key.
    pub fn send_media_command(&mut self, command: Command) {
        self.desktop.send(command);
        self.settle();
    }

    /// Pastes `text` the way a terminal with bracketed paste delivers it.
    pub fn paste(&mut self, text: &str) {
        self.app.handle_event(Event::Paste(text.to_owned()));
        self.settle();
    }

    pub fn advance(&mut self, by: Duration) {
        self.clock.advance(by);
        self.settle();
    }

    /// Lets the application work until `condition` holds, without moving
    /// the clock: for what only the network decides, such as how much of a
    /// media file has arrived when the CDN holds back the rest.
    pub fn wait_until(&mut self, condition: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        while !condition(self) {
            assert!(
                Instant::now() < deadline,
                "the awaited condition never held:\n{}",
                self.screen()
            );
            std::thread::sleep(Duration::from_millis(1));
            self.settle();
        }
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

    /// Columns and rows of the terminal.
    pub fn size(&self) -> (u16, u16) {
        let area = self.terminal.backend().buffer().area;
        (area.width, area.height)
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

    /// What the desktop's Media Controls were shown.
    pub fn desktop(&self) -> &DesktopControls {
        &self.desktop
    }

    pub fn deezer(&self) -> &FixtureServer {
        &self.deezer
    }

    /// Where the ARL is stored in this launch's data directory.
    pub fn arl_path(&self) -> PathBuf {
        ArlStore::in_data_home(self.data_dir.path())
            .path()
            .to_owned()
    }

    /// Where the times of the searches sent are kept in this launch's data
    /// directory.
    pub fn searches_path(&self) -> PathBuf {
        SearchTimesStore::in_data_home(self.data_dir.path())
            .path()
            .to_owned()
    }

    /// Every file in this launch's data and configuration directories, in
    /// path order.
    pub fn files_on_disk(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut directories = vec![
            self.data_dir.path().to_owned(),
            self.config_dir.path().to_owned(),
        ];
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(&directory).expect("a readable directory") {
                let path = entry.expect("a readable entry").path();
                if path.is_dir() {
                    directories.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        files.sort();
        files
    }

    /// The configuration file of this launch.
    pub fn config_path(&self) -> PathBuf {
        ConfigFile::in_config_home(self.config_dir.path())
            .path()
            .to_owned()
    }

    /// Closes the application and keeps its data for the next launch.
    pub fn close(self) -> TempDir {
        self.data_dir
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
