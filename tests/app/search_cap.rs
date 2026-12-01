//! The daily cap on searches: on top of the per-request rate limit, a few
//! hundred searches a day is what got another client blocked by Deezer.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use std::os::unix::fs::PermissionsExt;

use crate::support::{Harness, Launch, TempDir, Upstream};

const DAILY_SEARCHES: usize = 300;
/// Long enough for the search pause to be over and, at one search a
/// second, for the rate limit never to hold a search back.
const PAUSE: Duration = Duration::from_secs(1);
const LIMIT_REACHED: &str = "Daily search limit reached";

/// Types a fresh query and waits for it to be sent: one search.
fn search(harness: &mut Harness) {
    harness.press(KeyCode::Backspace);
    harness.press(KeyCode::Char('a'));
    harness.advance(PAUSE);
}

/// Runs `count` searches, one a second, the first one second after launch.
fn search_times(harness: &mut Harness, count: usize) {
    for _ in 0..count {
        search(harness);
    }
}

fn searches_sent(harness: &Harness) -> usize {
    harness
        .deezer()
        .requests(Upstream::PublicApi)
        .into_iter()
        .filter(|request| request.target.starts_with("/search/track"))
        .count()
}

#[test]
fn a_search_beyond_the_daily_limit_is_not_sent_and_the_popup_says_when_the_next_one_is() {
    let mut harness = Harness::launch();
    search_times(&mut harness, DAILY_SEARCHES);
    assert_eq!(searches_sent(&harness), DAILY_SEARCHES);
    assert!(!harness.screen().contains(LIMIT_REACHED));

    search(&mut harness);

    assert_eq!(searches_sent(&harness), DAILY_SEARCHES);
    let screen = harness.screen();
    assert!(screen.contains(LIMIT_REACHED), "{screen}");
    // The first search went out one second after launch, the refused one
    // 301 seconds after it: the first leaves the 24 hours 23 h 55 min later.
    assert!(
        screen.contains("Next search available in 23 h 55 min"),
        "{screen}"
    );
}

#[test]
fn while_the_limit_is_reached_typing_still_shows_in_the_field() {
    let mut harness = Harness::launch();
    search_times(&mut harness, DAILY_SEARCHES + 1);

    for character in "xyz".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);

    assert_eq!(searches_sent(&harness), DAILY_SEARCHES);
    let screen = harness.screen();
    assert!(screen.contains("axyz"), "{screen}");
    assert!(screen.contains(LIMIT_REACHED), "{screen}");
}

#[test]
fn a_search_goes_out_once_the_first_of_the_day_is_24_hours_old() {
    let mut harness = Harness::launch();
    search_times(&mut harness, DAILY_SEARCHES + 1);

    // The first search went out at 1 s, the refused one was due at 301 s.
    harness.advance(Duration::from_secs(24 * 60 * 60) - Duration::from_secs(301));
    assert_eq!(searches_sent(&harness), DAILY_SEARCHES);

    harness.advance(PAUSE);

    assert_eq!(searches_sent(&harness), DAILY_SEARCHES + 1);
    assert!(!harness.screen().contains(LIMIT_REACHED));
}

#[test]
fn the_count_of_the_day_survives_a_relaunch() {
    let mut first = Harness::launch();
    search_times(&mut first, DAILY_SEARCHES);
    let mut harness = Launch::signed_in()
        .data_dir(first.close())
        .later(Duration::from_secs(60 * 60))
        .start();

    search(&mut harness);

    assert_eq!(searches_sent(&harness), 0);
    let screen = harness.screen();
    assert!(screen.contains(LIMIT_REACHED), "{screen}");
    // The first search went out at 1 s, the refused one at 1 h 1 s.
    assert!(
        screen.contains("Next search available in 23 h 00 min"),
        "{screen}"
    );
}

#[test]
fn only_the_times_of_searches_are_kept_in_a_file_only_the_listener_can_read() {
    let mut harness = Harness::launch();
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);

    let path = harness.searches_path();
    let text = std::fs::read_to_string(&path).expect("a readable file");
    // The clock starts at Unix second 1_796_077_512; the search went out
    // one second later.
    assert_eq!(text, "1796077513\n");
    let mode = std::fs::metadata(&path)
        .expect("the searches are kept")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
}

#[test]
fn opening_artists_and_albums_does_not_count_as_searching() {
    let mut harness = Harness::launch();
    serve_daft_punk(&harness);
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);
    // The first Artist, below the one Track, then its first Album.
    harness.press(KeyCode::Down);
    harness.press(KeyCode::Enter);
    harness.advance(PAUSE);
    for _ in 0..3 {
        harness.press(KeyCode::Down);
    }
    harness.press(KeyCode::Enter);
    harness.advance(PAUSE);
    let public_api_requests = harness.deezer().requests(Upstream::PublicApi).len();
    assert!(public_api_requests >= 6, "{public_api_requests}");
    harness.press(KeyCode::Esc);
    harness.press(KeyCode::Esc);
    for _ in 0.."daft punk".len() {
        harness.press(KeyCode::Backspace);
    }
    // Browsing used the rate limit's budget up for a while.
    harness.advance(Duration::from_secs(10));

    search_times(&mut harness, DAILY_SEARCHES - 1);

    assert_eq!(searches_sent(&harness), DAILY_SEARCHES);
    assert!(!harness.screen().contains(LIMIT_REACHED));
}

#[test]
fn a_count_that_cannot_be_read_says_so_and_searching_goes_on() {
    let data_dir = TempDir::new();
    // A directory where the times should be kept makes them unreadable.
    std::fs::create_dir_all(data_dir.path().join("odn").join("searches"))
        .expect("the blocking directory is created");
    let mut harness = Launch::signed_in().data_dir(data_dir).size(160, 30).start();
    let screen = harness.screen();
    assert!(screen.contains("could not read"), "{screen}");

    search(&mut harness);

    assert_eq!(searches_sent(&harness), 1);
    let screen = harness.screen();
    assert!(screen.contains("could not save"), "{screen}");
}

/// A search for "daft punk" finds Daft Punk, whose Top Tracks and Albums
/// are served, and the Album Discovery.
fn serve_daft_punk(harness: &Harness) {
    for (target, fixture) in [
        ("/search/track?q=daft+punk", "public_api/search_track.json"),
        (
            "/search/artist?q=daft+punk",
            "public_api/search_artist.json",
        ),
        ("/search/album?q=daft+punk", "public_api/search_album.json"),
        ("/artist/27/top?limit=10", "public_api/artist_top.json"),
        ("/artist/27/albums", "public_api/artist_albums.json"),
        ("/album/302127", "public_api/album.json"),
    ] {
        harness
            .deezer()
            .serve(Upstream::PublicApi, "GET", target, fixture);
    }
}
