//! Albums: found by the search, opened, and played from any of their Tracks.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::{Color, Modifier};

use crate::listens::{accept_listens, listens};
use crate::mix::{MIX_CALL, RECORDED_MIX, next_line, serve_media_of, starts_with_samples_of};
use crate::search::{
    placeholder_cards, popup_shows, selected_rows, selected_track, shimmer, spinner_beside,
};
use crate::support::{Harness, Upstream};
use crate::visual_language::assert_footer_keys_are_badges;

const SEARCH_TITLE: &str = "\u{f002} Search";
const ALBUM_CALL: &str = "/album/302127";
/// Tracks of the recorded Album "Discovery", in its order.
const AERODYNAMIC: u64 = 3135554;
const DIGITAL_LOVE: u64 = 3135555;
const HARDER_BETTER: u64 = 3135556;
const TOO_LONG: u64 = 3135566;
/// A Track of the recorded Mix that is not on the Album.
const AROUND_THE_WORLD: u64 = 3167843;
/// Seconds of synthetic media served for each Track.
const TRACK_SECONDS: u64 = 30;

const TOKYO_NIGHT_COMMENT: Color = Color::Rgb(0x56, 0x5f, 0x89);
/// Long enough for any search pause to be over.
const PAUSE: Duration = Duration::from_secs(1);

/// A search for "daft punk" finds one Track, then Albums, "Discovery"
/// second among them.
fn serve_search_and_album(harness: &Harness) {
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
        "/search/album?q=daft+punk",
        "public_api/search_album.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        ALBUM_CALL,
        "public_api/album.json",
    );
}

fn search_daft_punk(harness: &mut Harness) {
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);
}

/// Searches, then opens "Discovery": below the one Track and the first
/// Album.
fn open_discovery(harness: &mut Harness) {
    search_daft_punk(harness);
    harness.press(KeyCode::Down);
    harness.press(KeyCode::Down);
    harness.press(KeyCode::Enter);
}

/// Opens "Discovery" and presses Enter on its Track at `position` (from 0).
fn play_discovery_from(harness: &mut Harness, position: usize) {
    open_discovery(harness);
    for _ in 0..position {
        harness.press(KeyCode::Down);
    }
    harness.press(KeyCode::Enter);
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

fn footer(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned()
}

fn mix_requests(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == MIX_CALL)
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect()
}

#[test]
fn search_results_show_albums_alongside_tracks_as_cards() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);

    search_daft_punk(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    let (details_x, details_y) = position_of(&harness, "Daft Punk · 14 Tracks");
    let name_y = details_y - 1;
    let name_line = screen.lines().nth(usize::from(name_y)).unwrap_or_default();
    assert!(name_line.contains("Discovery"), "{screen}");
    // Not selected: only the selected name is bold.
    assert!(
        !harness
            .cell(details_x, name_y)
            .modifier
            .contains(Modifier::BOLD)
    );
    assert_eq!(harness.cell(details_x, details_y).fg, TOKYO_NIGHT_COMMENT);
    assert!(position_of(&harness, "Random Access Memories").1 < name_y);
}

#[test]
fn an_opened_albums_tracks_are_cards_with_the_same_selection_as_the_search() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    open_discovery(&mut harness);

    harness.press(KeyCode::Down);

    let screen = harness.screen();
    assert_eq!(selected_track(&harness), "2. Aerodynamic", "{screen}");
    let (x, y) = position_of(&harness, "2. Aerodynamic");
    assert_eq!(selected_rows(&harness), [y, y + 1], "{screen}");
    assert_ne!(harness.cell(x - 2, y).symbol().trim(), "", "{screen}");
    assert!(!screen.contains("▌"), "{screen}");
}

#[test]
fn the_track_now_playing_is_marked_in_its_album() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    serve_media_of(&harness, AERODYNAMIC);
    play_discovery_from(&mut harness, 1);

    harness.press(KeyCode::Char('/'));

    let screen = harness.screen();
    let (x, y) = position_of(&harness, "2. Aerodynamic");
    assert_eq!(harness.cell(x - 2, y).symbol(), "●", "{screen}");
    let (x, y) = position_of(&harness, "3. Digital Love");
    assert_ne!(harness.cell(x - 2, y).symbol(), "●", "{screen}");
}

#[test]
fn enter_on_an_album_offers_to_open_it() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    search_daft_punk(&mut harness);

    harness.press(KeyCode::Down);

    let footer = footer(&harness);
    assert!(footer.contains("Enter Open"), "{footer}");
}

#[test]
fn opening_an_album_shows_its_tracks_in_order() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);

    open_discovery(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_TITLE), "{screen}");
    assert!(!screen.contains("Random Access Memories"), "{screen}");
    let rows: Vec<u16> = [
        "One More Time",
        "Aerodynamic",
        "Digital Love",
        "Crescendolls",
    ]
    .iter()
    .map(|title| position_of(&harness, title).1)
    .collect();
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]), "{screen}");
    assert!(
        harness
            .deezer()
            .requests(Upstream::PublicApi)
            .iter()
            .any(|request| request.target == ALBUM_CALL)
    );
}

#[test]
fn the_last_tracks_of_a_long_album_can_be_reached() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    open_discovery(&mut harness);
    assert!(!harness.screen().contains("Too Long"));

    for _ in 0..13 {
        harness.press(KeyCode::Char('j'));
    }

    let screen = harness.screen();
    assert!(screen.contains("Too Long"), "{screen}");
}

#[test]
fn enter_on_a_track_of_the_album_plays_the_album_from_it_onward() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    let digital_love = serve_media_of(&harness, DIGITAL_LOVE);
    let harder_better = serve_media_of(&harness, HARDER_BETTER);

    play_discovery_from(&mut harness, 2);

    let screen = harness.screen();
    assert!(!screen.contains(SEARCH_TITLE), "{screen}");
    assert!(screen.contains("Digital Love"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &digital_love
    ));
    assert!(next_line(&harness).contains("Harder, Better"), "{screen}");

    harness.advance(Duration::from_secs(TRACK_SECONDS + 1));

    let screen = harness.screen();
    assert!(screen.contains("Harder, Better"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &harder_better
    ));
    assert!(next_line(&harness).contains("Crescendolls"), "{screen}");
    assert!(mix_requests(&harness).is_empty());
}

#[test]
fn within_the_first_three_seconds_previous_goes_to_the_preceding_track_of_the_album() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    serve_media_of(&harness, DIGITAL_LOVE);
    serve_media_of(&harness, HARDER_BETTER);
    let aerodynamic = serve_media_of(&harness, AERODYNAMIC);
    play_discovery_from(&mut harness, 2);
    harness.advance(Duration::from_secs(1));

    harness.press(KeyCode::Char('p'));

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
    assert!(next_line(&harness).contains("Digital Love"), "{screen}");
}

#[test]
fn the_footer_offers_previous_when_a_track_comes_before() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    serve_media_of(&harness, DIGITAL_LOVE);
    serve_media_of(&harness, HARDER_BETTER);

    play_discovery_from(&mut harness, 2);

    let footer = footer(&harness);
    assert!(footer.contains("p Previous"), "{footer}");
}

#[test]
fn when_the_album_ends_a_mix_seeded_by_its_last_track_takes_over() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    serve_media_of(&harness, TOO_LONG);
    let around_the_world = serve_media_of(&harness, AROUND_THE_WORLD);
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);

    play_discovery_from(&mut harness, 13);
    harness.advance(Duration::from_secs(TRACK_SECONDS + 1));

    let requests = mix_requests(&harness);
    assert!(!requests.is_empty());
    assert!(
        requests[0].contains(&format!("\"sng_id\":\"{TOO_LONG}\"")),
        "{}",
        requests[0]
    );
    // The Mix opens with Tracks of the Album, already heard or skipped.
    let screen = harness.screen();
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &around_the_world
    ));
}

#[test]
fn escape_goes_back_from_the_album_to_the_results_then_closes_the_popup() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    open_discovery(&mut harness);
    let in_the_album = footer(&harness);
    assert!(in_the_album.contains("Esc Back"), "{in_the_album}");
    assert_footer_keys_are_badges(&harness);

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_TITLE), "{screen}");
    assert!(screen.contains("Random Access Memories"), "{screen}");
    assert!(screen.contains("daft punk"), "{screen}");

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(!screen.contains(SEARCH_TITLE), "{screen}");
}

#[test]
fn a_track_played_from_an_album_is_reported_as_played_from_its_album_page() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    serve_media_of(&harness, DIGITAL_LOVE);
    accept_listens(&harness);
    play_discovery_from(&mut harness, 2);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    harness.advance(Duration::from_secs(10));

    let listens = listens(&harness);
    assert_eq!(listens.len(), 1, "{listens:?}");
    assert_eq!(listens[0]["media"]["id"], DIGITAL_LOVE.to_string());
    assert_eq!(listens[0]["ctxt"]["t"], "album_page");
    assert_eq!(listens[0]["ctxt"]["id"], "302127");
}

#[test]
fn an_albums_tracks_load_with_the_same_placeholders_shimmer_and_spinner_as_the_search() {
    let mut harness = Harness::launch();
    serve_search_and_album(&harness);
    harness
        .deezer()
        .hold(Upstream::PublicApi, "GET", ALBUM_CALL);

    open_discovery(&mut harness);
    harness.advance(Duration::from_millis(10));

    let screen = harness.screen();
    assert!(placeholder_cards(&harness, "tracks") >= 1, "{screen}");
    assert!(spinner_beside(&harness, "tracks").is_some(), "{screen}");
    let (tint, before) = shimmer(&harness, &["tracks"]);
    harness.advance(Duration::from_millis(250));
    let (_, after) = shimmer(&harness, &["tracks"]);
    assert_ne!(before, after, "{}", harness.screen());

    harness
        .deezer()
        .release(Upstream::PublicApi, "GET", ALBUM_CALL);
    harness.advance(Duration::from_millis(10));

    let screen = harness.screen();
    assert!(screen.contains("1. One More Time"), "{screen}");
    assert_eq!(spinner_beside(&harness, "tracks"), None, "{screen}");
    assert!(!popup_shows(&harness, tint), "{screen}");
}
