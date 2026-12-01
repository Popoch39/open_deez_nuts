//! Artists: found by the search, opened to their Top Tracks and Albums, and
//! played.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::{Color, Modifier};

use crate::listens::{accept_listens, listens};
use crate::mix::{MIX_CALL, RECORDED_MIX, next_line, serve_media_of, starts_with_samples_of};
use crate::search::{placeholder_cards, popup_shows, shimmer, spinner_beside};
use crate::support::{Harness, Upstream};
use crate::visual_language::assert_footer_keys_are_badges;

const SEARCH_TITLE: &str = "\u{f002} Search";
const TOP_TRACKS_CALL: &str = "/artist/27/top?limit=10";
const ARTIST_ALBUMS_CALL: &str = "/artist/27/albums";
const DISCOVERY_CALL: &str = "/album/302127";
/// The recorded Top Tracks of Daft Punk, most popular first.
const INSTANT_CRUSH: u64 = 67238732;
const GET_LUCKY: u64 = 66609426;
const ONE_MORE_TIME: u64 = 3135553;
/// Seconds of synthetic media served for each Track.
const TRACK_SECONDS: u64 = 30;

const TOKYO_NIGHT_COMMENT: Color = Color::Rgb(0x56, 0x5f, 0x89);
/// Long enough for any search pause to be over.
const PAUSE: Duration = Duration::from_secs(1);

/// A search for "daft punk" finds one Track, then Artists, "Daft Punk"
/// first among them, then Albums.
fn serve_search(harness: &Harness) {
    let deezer = harness.deezer();
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=daft+punk",
        "public_api/search_track.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/artist?q=daft+punk",
        "public_api/search_artist.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/album?q=daft+punk",
        "public_api/search_album.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        TOP_TRACKS_CALL,
        "public_api/artist_top.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        ARTIST_ALBUMS_CALL,
        "public_api/artist_albums.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        DISCOVERY_CALL,
        "public_api/album.json",
    );
}

fn search_daft_punk(harness: &mut Harness) {
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);
}

/// Searches, then opens "Daft Punk": the first Artist, below the one Track.
fn open_daft_punk(harness: &mut Harness) {
    search_daft_punk(harness);
    harness.press(KeyCode::Down);
    harness.press(KeyCode::Enter);
}

/// Opens "Daft Punk" and presses Enter on the entry at `position` (from 0):
/// the three Top Tracks, then the three Albums.
fn enter_on_daft_punk_entry(harness: &mut Harness, position: usize) {
    open_daft_punk(harness);
    for _ in 0..position {
        harness.press(KeyCode::Down);
    }
    harness.press(KeyCode::Enter);
}

fn footer(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned()
}

fn public_api_targets(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PublicApi)
        .into_iter()
        .map(|request| request.target)
        .collect()
}

/// The row and column where `text` first appears on screen.
fn position_of(harness: &Harness, text: &str) -> (u16, u16) {
    harness
        .screen()
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            line.find(text).map(|byte| {
                let column = line[..byte].chars().count();
                (column as u16, row as u16)
            })
        })
        .unwrap_or_else(|| panic!("{text:?} is not on screen:\n{}", harness.screen()))
}

#[test]
fn search_results_show_artists_between_tracks_and_albums_as_cards() {
    let mut harness = Harness::launch();
    serve_search(&harness);

    search_daft_punk(&mut harness);

    let screen = harness.screen();
    let (details_x, details_y) = position_of(&harness, "39 Albums");
    let name_y = details_y - 1;
    let name_line = screen.lines().nth(usize::from(name_y)).unwrap_or_default();
    assert!(name_line.contains("Daft Punk"), "{screen}");
    // Not selected: only the selected name is bold.
    assert!(
        !harness
            .cell(details_x, name_y)
            .modifier
            .contains(Modifier::BOLD)
    );
    assert_eq!(harness.cell(details_x, details_y).fg, TOKYO_NIGHT_COMMENT);
    assert!(screen.contains("Justice"), "{screen}");
    assert!(position_of(&harness, "One More Time").1 < name_y);
    assert!(name_y < position_of(&harness, "Random Access Memories").1);
}

#[test]
fn opening_an_artist_shows_their_top_tracks_then_their_albums() {
    // Wide enough for the preview panel, which names the Artist.
    let mut harness = Harness::launch_with_size(120, 30);
    serve_search(&harness);

    open_daft_punk(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_TITLE), "{screen}");
    assert!(!screen.contains("Justice"), "{screen}");
    let rows: Vec<u16> = [
        "top tracks",
        "Instant Crush",
        "Get Lucky (Radio Edit",
        "One More Time",
        "Daft Punk · 2013",
        "Daft Punk · 2001",
        "Homework",
    ]
    .iter()
    .map(|text| position_of(&harness, text).1)
    .collect();
    // Beside the list rather than above it, which starts at the top.
    let preview = position_of(&harness, "39 Albums").0;
    assert!(
        preview > position_of(&harness, "Instant Crush").0,
        "{screen}"
    );
    assert_eq!(
        rows[0],
        position_of(&harness, SEARCH_TITLE).1 + 1,
        "{screen}"
    );
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]), "{screen}");
    let targets = public_api_targets(&harness);
    assert!(targets.iter().any(|target| target == TOP_TRACKS_CALL));
    assert!(targets.iter().any(|target| target == ARTIST_ALBUMS_CALL));
}

#[test]
fn starting_an_artist_plays_their_top_tracks_in_order_of_popularity() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    let instant_crush = serve_media_of(&harness, INSTANT_CRUSH);
    let get_lucky = serve_media_of(&harness, GET_LUCKY);
    open_daft_punk(&mut harness);
    let in_the_artist = footer(&harness);
    assert!(in_the_artist.contains("s Start Artist"), "{in_the_artist}");
    assert_footer_keys_are_badges(&harness);

    harness.press(KeyCode::Char('s'));

    let screen = harness.screen();
    assert!(!screen.contains(SEARCH_TITLE), "{screen}");
    assert!(screen.contains("Instant Crush"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &instant_crush
    ));
    assert!(next_line(&harness).contains("Get Lucky"), "{screen}");

    harness.advance(Duration::from_secs(TRACK_SECONDS + 1));

    let screen = harness.screen();
    assert!(screen.contains("Get Lucky"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &get_lucky
    ));
    assert!(next_line(&harness).contains("One More Time"), "{screen}");
}

#[test]
fn enter_on_a_top_track_plays_the_top_tracks_from_it_onward() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    let get_lucky = serve_media_of(&harness, GET_LUCKY);
    serve_media_of(&harness, ONE_MORE_TIME);

    enter_on_daft_punk_entry(&mut harness, 1);

    let screen = harness.screen();
    assert!(!screen.contains(SEARCH_TITLE), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &get_lucky
    ));
    assert!(next_line(&harness).contains("One More Time"), "{screen}");
}

#[test]
fn when_the_top_tracks_end_a_mix_seeded_by_the_last_one_takes_over() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    serve_media_of(&harness, ONE_MORE_TIME);
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);

    enter_on_daft_punk_entry(&mut harness, 2);
    harness.advance(Duration::from_secs(TRACK_SECONDS + 1));

    let mixes: Vec<String> = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == MIX_CALL)
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect();
    assert!(!mixes.is_empty());
    assert!(
        mixes[0].contains(&format!("\"sng_id\":\"{ONE_MORE_TIME}\"")),
        "{}",
        mixes[0]
    );
}

#[test]
fn opening_one_of_the_artists_albums_shows_the_album_screen() {
    // Wide enough for the preview panel, which names the Album.
    let mut harness = Harness::launch_with_size(120, 30);
    serve_search(&harness);

    enter_on_daft_punk_entry(&mut harness, 4);

    let screen = harness.screen();
    assert!(screen.contains("Discovery"), "{screen}");
    assert!(!screen.contains("top tracks"), "{screen}");
    let rows: Vec<u16> = ["One More Time", "Aerodynamic", "Digital Love"]
        .iter()
        .map(|title| position_of(&harness, title).1)
        .collect();
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]), "{screen}");
}

#[test]
fn escape_goes_back_one_level_at_a_time_then_closes_the_popup() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    enter_on_daft_punk_entry(&mut harness, 4);

    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(screen.contains("top tracks"), "{screen}");

    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(screen.contains("Justice"), "{screen}");
    assert!(screen.contains("daft punk"), "{screen}");

    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(!screen.contains(SEARCH_TITLE), "{screen}");
}

#[test]
fn reopening_the_popup_after_starting_an_artist_returns_to_the_artist() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    serve_media_of(&harness, INSTANT_CRUSH);
    open_daft_punk(&mut harness);
    harness.press(KeyCode::Char('s'));
    assert!(!harness.screen().contains(SEARCH_TITLE));

    harness.press(KeyCode::Char('/'));

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_TITLE), "{screen}");
    assert!(screen.contains("top tracks"), "{screen}");
    harness.press(KeyCode::Esc);
    assert!(harness.screen().contains("Justice"));
}

#[test]
fn browsing_the_catalogue_does_not_hold_back_playback() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    let digital_love = serve_media_of(&harness, 3135555);
    // The search, three visits to the Artist and the opening of an Album
    // take ten requests to the catalogue: as many as it is allowed at once.
    open_daft_punk(&mut harness);
    for _ in 0..2 {
        harness.press(KeyCode::Esc);
        harness.press(KeyCode::Enter);
    }
    for _ in 0..4 {
        harness.press(KeyCode::Down);
    }
    harness.press(KeyCode::Enter);
    harness.press(KeyCode::Down);
    harness.press(KeyCode::Down);

    harness.press(KeyCode::Enter);

    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &digital_love
    ));
}

#[test]
fn a_top_track_played_from_an_artist_is_reported_as_played_from_their_top_tracks() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    serve_media_of(&harness, INSTANT_CRUSH);
    accept_listens(&harness);
    open_daft_punk(&mut harness);
    harness.press(KeyCode::Char('s'));
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    harness.advance(Duration::from_secs(10));

    let listens = listens(&harness);
    assert_eq!(listens.len(), 1, "{listens:?}");
    assert_eq!(listens[0]["media"]["id"], INSTANT_CRUSH.to_string());
    assert_eq!(listens[0]["ctxt"]["t"], "artist_top");
    assert_eq!(listens[0]["ctxt"]["id"], "27");
}

#[test]
fn an_artists_lists_load_with_the_same_placeholders_shimmer_and_spinners_as_the_search() {
    let mut harness = Harness::launch();
    serve_search(&harness);
    let deezer = harness.deezer();
    deezer.hold(Upstream::PublicApi, "GET", TOP_TRACKS_CALL);
    deezer.hold(Upstream::PublicApi, "GET", ARTIST_ALBUMS_CALL);

    open_daft_punk(&mut harness);
    harness.advance(Duration::from_millis(10));

    let screen = harness.screen();
    assert!(placeholder_cards(&harness, "top tracks") >= 1, "{screen}");
    assert_eq!(placeholder_cards(&harness, "albums"), 3, "{screen}");
    let spinners = ["top tracks", "albums"].map(|name| spinner_beside(&harness, name));
    assert!(spinners.iter().all(Option::is_some), "{screen}");
    let (tint, before) = shimmer(&harness, &["top tracks", "albums"]);
    harness.advance(Duration::from_millis(250));
    let (_, after) = shimmer(&harness, &["top tracks", "albums"]);
    assert_ne!(before, after, "{}", harness.screen());

    let deezer = harness.deezer();
    deezer.release(Upstream::PublicApi, "GET", TOP_TRACKS_CALL);
    deezer.release(Upstream::PublicApi, "GET", ARTIST_ALBUMS_CALL);
    harness.advance(Duration::from_millis(10));

    let screen = harness.screen();
    assert!(screen.contains("Instant Crush"), "{screen}");
    assert!(screen.contains("Discovery"), "{screen}");
    assert_eq!(spinner_beside(&harness, "top tracks"), None, "{screen}");
    assert_eq!(spinner_beside(&harness, "albums"), None, "{screen}");
    assert!(!popup_shows(&harness, tint), "{screen}");
}
