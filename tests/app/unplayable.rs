//! Tracks that cannot be played: removed from the catalogue, blocked in the
//! Listener's country, or failing to load.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::mix::{
    AERODYNAMIC, AROUND_THE_WORLD, MIX_CALL, RATE_LIMIT_WINDOW, RECORDED_MIX, downloads_of,
    media_file_of, serve_media_of, starts_with_samples_of,
};
use crate::playing::{
    LIST_DATA_CALL, MEDIA_URL_CALL, PAUSE, RECORDED_CDN, SEARCH_TITLE, TRACK_ID, play_first_result,
    recorded_media_urls, serve_media, serve_track,
};
use crate::search::{TOKYO_NIGHT_COMMENT, position_of};
use crate::support::{Harness, SyntheticMedia, Upstream, read_fixture, synthetic_media};

/// What the media service answers for a Track it will not serve.
const REFUSED_MEDIA: &str = "media/get_url_error_invalid_track_token.json";

/// Serves Track `track_id` as Deezer serves one it refuses to play: its
/// track data, then a media service error for its track token.
fn serve_unplayable(harness: &Harness, track_id: u64) {
    let deezer = harness.deezer();
    let track_token = format!("FAKE_TRACK_TOKEN_{track_id}");
    let list_data = String::from_utf8(read_fixture("private_api/song_get_list_data.json"))
        .expect("UTF-8 fixture")
        .replace("FAKE_TRACK_TOKEN", &track_token);
    deezer.serve_body_matching(
        Upstream::PrivateApi,
        "POST",
        LIST_DATA_CALL,
        &format!("[{track_id}]"),
        list_data.into_bytes(),
    );
    deezer.serve_body_matching(
        Upstream::Media,
        "POST",
        MEDIA_URL_CALL,
        &track_token,
        read_fixture(REFUSED_MEDIA),
    );
}

/// The Track started from the search results and the recorded Mix it seeds.
fn serve_track_and_recorded_mix(harness: &Harness) {
    serve_track(harness);
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);
}

/// A Mix answer listing `tracks` (id, title), all by Daft Punk on
/// Discovery. Derived from the recorded Mix, keeping only the fields read.
fn mix_of(tracks: &[(u64, &str)]) -> Vec<u8> {
    let data: Vec<String> = tracks
        .iter()
        .map(|(id, title)| {
            format!(
                r#"{{"SNG_ID":"{id}","SNG_TITLE":"{title}","ART_NAME":"Daft Punk","ALB_TITLE":"Discovery","DURATION":"200"}}"#
            )
        })
        .collect();
    format!(
        r#"{{"error":[],"results":{{"data":[{}]}}}}"#,
        data.join(",")
    )
    .into_bytes()
}

/// Starts the first search result, its Mix being `tracks`.
fn play_first_result_then_mix(harness: &mut Harness, tracks: &[(u64, &str)]) {
    serve_track(harness);
    harness
        .deezer()
        .serve_body(Upstream::PrivateApi, "POST", MIX_CALL, mix_of(tracks));
    play_first_result(harness);
}

/// The key hints, on the last row; "Space Pause" only while a Track plays.
fn footer(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned()
}

/// Lets every request held back by the rate limit go out, twice over.
fn wait_for_held_requests(harness: &mut Harness) {
    harness.advance(RATE_LIMIT_WINDOW);
    harness.advance(RATE_LIMIT_WINDOW);
}

#[test]
fn an_unplayable_track_in_the_queue_is_skipped_with_a_notice_naming_it() {
    let mut harness = Harness::launch();
    // Long enough to still play once the rate limit has room again.
    serve_media(
        &harness,
        &recorded_media_urls(),
        synthetic_media(TRACK_ID, 20),
    );
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);
    serve_unplayable(&harness, AERODYNAMIC);
    let around_the_world = serve_media_of(&harness, AROUND_THE_WORLD);
    play_first_result(&mut harness);
    // The search, the Track, its Mix and the failed prefetch used up the
    // rate limit: let Around the World load as soon as it is next.
    harness.advance(RATE_LIMIT_WINDOW);

    harness.press(KeyCode::Char('n'));

    let screen = harness.screen();
    assert!(screen.contains("Skipped “Aerodynamic”"), "{screen}");
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(footer(&harness).contains("Pause"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &around_the_world
    ));
}

#[test]
fn the_skip_notice_goes_away_after_a_while() {
    let mut harness = Harness::launch();
    serve_track_and_recorded_mix(&harness);
    serve_unplayable(&harness, AERODYNAMIC);
    serve_media_of(&harness, AROUND_THE_WORLD);
    play_first_result(&mut harness);
    harness.press(KeyCode::Char('n'));
    assert!(harness.screen().contains("Skipped"));

    harness.advance(Duration::from_secs(10));

    let screen = harness.screen();
    assert!(!screen.contains("Skipped"), "{screen}");
    assert!(screen.contains("Around the World"), "{screen}");
    assert_eq!(downloads_of(&harness, AERODYNAMIC), 0);
}

#[test]
fn after_three_unplayable_tracks_in_a_row_playback_stops_with_an_explanation() {
    let mut harness = Harness::launch();
    for id in [1001, 1002, 1003] {
        serve_unplayable(&harness, id);
    }
    serve_media_of(&harness, 1004);
    play_first_result_then_mix(
        &mut harness,
        &[
            (1001, "Blocked One"),
            (1002, "Blocked Two"),
            (1003, "Blocked Three"),
            (1004, "Playable Four"),
        ],
    );

    harness.press(KeyCode::Char('n'));
    wait_for_held_requests(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Blocked Three"), "{screen}");
    assert!(
        screen.contains("3 Tracks in a row could not be played"),
        "{screen}"
    );
    assert!(!footer(&harness).contains("Pause"), "{screen}");
    assert_eq!(downloads_of(&harness, 1004), 0);
}

#[test]
fn a_track_that_plays_resets_the_count_of_unplayable_ones() {
    let mut harness = Harness::launch();
    for id in [1001, 1003, 1004] {
        serve_unplayable(&harness, id);
    }
    serve_media_of(&harness, 1002);
    let fifth = serve_media_of(&harness, 1005);
    play_first_result_then_mix(
        &mut harness,
        &[
            (1001, "Blocked One"),
            (1002, "Playable Two"),
            (1003, "Blocked Three"),
            (1004, "Blocked Four"),
            (1005, "Playable Five"),
        ],
    );
    harness.press(KeyCode::Char('n'));
    wait_for_held_requests(&mut harness);
    assert!(harness.screen().contains("Playable Two"));

    harness.press(KeyCode::Char('n'));
    wait_for_held_requests(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Playable Five"), "{screen}");
    assert!(footer(&harness).contains("Pause"), "{screen}");
    assert!(starts_with_samples_of(&harness.audio().samples(), &fifth));
}

/// The first result of `search_track.json` as the public API lists a Track
/// it cannot serve: `readable` false. Derived from the recorded search.
fn serve_unreadable_search(harness: &Harness) {
    let search = String::from_utf8(read_fixture("public_api/search_track.json"))
        .expect("UTF-8 fixture")
        .replace(r#""readable": true"#, r#""readable": false"#);
    harness.deezer().serve_body(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=daft+punk",
        search.into_bytes(),
    );
}

fn search_daft_punk(harness: &mut Harness) {
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);
}

fn track_data_requests(harness: &Harness) -> usize {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .iter()
        .filter(|request| request.target == LIST_DATA_CALL)
        .count()
}

#[test]
fn a_track_deezer_lists_as_unreadable_is_dimmed_and_cannot_be_started() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_unreadable_search(&harness);

    search_daft_punk(&mut harness);
    let (x, y) = position_of(&harness, "One More Time");
    assert_eq!(harness.cell(x, y).fg, TOKYO_NIGHT_COMMENT);

    harness.press(KeyCode::Enter);

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_TITLE), "{screen}");
    assert_eq!(track_data_requests(&harness), 0);
}

#[test]
fn a_track_that_failed_to_play_is_dimmed_in_later_results_and_cannot_be_started_again() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_unplayable(&harness, TRACK_ID);
    play_first_result(&mut harness);
    assert!(harness.screen().contains("cannot be played"));
    assert_eq!(track_data_requests(&harness), 1);

    harness.press(KeyCode::Char('/'));
    let (x, y) = position_of(&harness, "One More Time");
    assert_eq!(harness.cell(x, y).fg, TOKYO_NIGHT_COMMENT);
    harness.press(KeyCode::Enter);

    assert!(harness.screen().contains(SEARCH_TITLE));
    assert_eq!(track_data_requests(&harness), 1);
}

/// Serves Aerodynamic, the first Track of the recorded Mix, with
/// `media_urls` as the media service's answer and `media` on the CDN; and
/// Around the World, after it, as it is.
fn serve_mix_with_aerodynamic(
    harness: &Harness,
    media_urls: String,
    media: Vec<u8>,
) -> SyntheticMedia {
    let around_the_world = serve_media_of(harness, AROUND_THE_WORLD);
    let deezer = harness.deezer();
    let track_token = format!("FAKE_TRACK_TOKEN_{AERODYNAMIC}");
    let list_data = String::from_utf8(read_fixture("private_api/song_get_list_data.json"))
        .expect("UTF-8 fixture")
        .replace("FAKE_TRACK_TOKEN", &track_token);
    deezer.serve_body_matching(
        Upstream::PrivateApi,
        "POST",
        LIST_DATA_CALL,
        &format!("[{AERODYNAMIC}]"),
        list_data.into_bytes(),
    );
    let media_path = format!("FAKE_PATH_{AERODYNAMIC}");
    deezer.serve_body_matching(
        Upstream::Media,
        "POST",
        MEDIA_URL_CALL,
        &track_token,
        media_urls
            .replace(RECORDED_CDN, &deezer.cdn_url())
            .replace("FAKE_PATH", &media_path)
            .into_bytes(),
    );
    deezer.serve_body(Upstream::Cdn, "GET", &media_file_of(AERODYNAMIC), media);
    around_the_world
}

/// Plays the first search result, long enough to still play once the rate
/// limit has room again, with the recorded Mix after it.
fn play_first_result_before_the_mix(harness: &mut Harness) {
    serve_media(
        harness,
        &recorded_media_urls(),
        synthetic_media(TRACK_ID, 20),
    );
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);
    play_first_result(harness);
    harness.advance(RATE_LIMIT_WINDOW);
}

fn assert_aerodynamic_skipped_for(harness: &Harness, around_the_world: &SyntheticMedia) {
    let screen = harness.screen();
    assert!(screen.contains("Skipped “Aerodynamic”"), "{screen}");
    assert!(!screen.contains("Deezer changed"), "{screen}");
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(footer(harness).contains("Pause"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        around_the_world
    ));
}

#[test]
fn a_track_whose_media_cannot_be_decoded_is_skipped() {
    let mut harness = Harness::launch();
    let around_the_world =
        serve_mix_with_aerodynamic(&harness, recorded_media_urls(), vec![0x42; 8192]);
    play_first_result_before_the_mix(&mut harness);

    harness.press(KeyCode::Char('n'));

    assert_aerodynamic_skipped_for(&harness, &around_the_world);
}

#[test]
fn a_track_whose_media_answer_is_not_understood_is_skipped() {
    let mut harness = Harness::launch();
    let around_the_world = serve_mix_with_aerodynamic(
        &harness,
        recorded_media_urls().replace("BF_CBC_STRIPE", "AES_256_GCM"),
        synthetic_media(AERODYNAMIC, 30).encrypted,
    );
    play_first_result_before_the_mix(&mut harness);

    harness.press(KeyCode::Char('n'));

    assert_aerodynamic_skipped_for(&harness, &around_the_world);
}

#[test]
fn a_track_that_fails_to_decode_partway_is_skipped() {
    let mut harness = Harness::launch();
    // Cut short a third of the way through, as a damaged download would be.
    let mut media = synthetic_media(AERODYNAMIC, 30).encrypted;
    media.truncate(media.len() / 3);
    let around_the_world = serve_mix_with_aerodynamic(&harness, recorded_media_urls(), media);
    play_first_result_before_the_mix(&mut harness);
    harness.press(KeyCode::Char('n'));
    assert!(harness.screen().contains("Aerodynamic"));

    harness.advance(Duration::from_secs(12));

    assert_aerodynamic_skipped_for(&harness, &around_the_world);
}
