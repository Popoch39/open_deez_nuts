//! Tracks that cannot be played: removed from the catalogue, blocked in the
//! Listener's country, or failing to load.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::mix::{
    AERODYNAMIC, AROUND_THE_WORLD, MIX_CALL, RATE_LIMIT_WINDOW, RECORDED_MIX, downloads_of,
    serve_media_of, starts_with_samples_of,
};
use crate::playing::{LIST_DATA_CALL, MEDIA_URL_CALL, play_first_result, serve_track};
use crate::support::{Harness, Upstream, read_fixture};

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
    serve_track_and_recorded_mix(&harness);
    serve_unplayable(&harness, AERODYNAMIC);
    let around_the_world = serve_media_of(&harness, AROUND_THE_WORLD);
    play_first_result(&mut harness);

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
