//! Losing the network, and getting it back.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::playing::{PAUSE, TRACK_SECONDS, play_first_result, serve_track};
use crate::support::Harness;

/// The playback screen's indicator.
const OFFLINE: &str = "Offline";
/// What the search popup says instead of results while offline.
const SEARCH_OFFLINE: &str = "Results will appear once Deezer is reachable again";
/// How long the player waits before its first retry.
const FIRST_RETRY: Duration = Duration::from_secs(2);
/// Short of a retry, to check that nothing was sent early.
const JUST_BEFORE: Duration = Duration::from_millis(100);

fn type_text(harness: &mut Harness, text: &str) {
    for character in text.chars() {
        harness.press(KeyCode::Char(character));
    }
}

/// Searches while online, then loses the network and presses Enter on the
/// first result.
fn start_the_first_result_offline(harness: &mut Harness) {
    type_text(harness, "daft punk");
    harness.advance(PAUSE);
    harness.deezer().go_offline();
    harness.press(KeyCode::Enter);
}

#[test]
fn audio_already_in_memory_keeps_playing_when_the_network_is_lost() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    play_first_result(&mut harness);

    harness.deezer().go_offline();
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    assert_eq!(harness.audio().samples(), media.samples);
}

#[test]
fn a_track_started_while_offline_waits_under_an_offline_indicator() {
    let mut harness = Harness::launch();
    serve_track(&harness);

    start_the_first_result_offline(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(!screen.contains("unreachable"), "{screen}");
    assert!(harness.audio().samples().is_empty());
}

#[test]
fn the_player_retries_on_its_own_waiting_longer_each_time() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    start_the_first_result_offline(&mut harness);
    assert_eq!(harness.deezer().refused_connections(), 1);

    harness.advance(FIRST_RETRY - JUST_BEFORE);
    assert_eq!(harness.deezer().refused_connections(), 1);
    harness.advance(JUST_BEFORE);
    assert_eq!(harness.deezer().refused_connections(), 2);

    harness.advance(FIRST_RETRY * 2 - JUST_BEFORE);
    assert_eq!(harness.deezer().refused_connections(), 2);
    harness.advance(JUST_BEFORE);
    assert_eq!(harness.deezer().refused_connections(), 3);
}

#[test]
fn when_the_network_returns_the_waiting_track_plays_from_its_start() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    start_the_first_result_offline(&mut harness);
    harness.advance(FIRST_RETRY);

    harness.deezer().come_back_online();
    harness.advance(FIRST_RETRY * 2);

    let screen = harness.screen();
    assert!(!screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(screen.contains("Playing"), "{screen}");
    let heard = harness.audio().samples();
    assert!(!heard.is_empty());
    assert_eq!(heard[..], media.samples[..heard.len()]);
}

#[test]
fn a_track_playing_through_an_outage_carries_on_from_where_it_was() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    play_first_result(&mut harness);
    harness.deezer().go_offline();
    harness.press(KeyCode::Char('/'));
    type_text(&mut harness, "x");
    harness.press(KeyCode::Backspace);
    harness.advance(PAUSE);
    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(screen.contains(OFFLINE), "{screen}");

    harness.deezer().come_back_online();
    harness.advance(FIRST_RETRY);

    let screen = harness.screen();
    assert!(!screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("0:03"), "{screen}");
    let heard = harness.audio().samples();
    assert_eq!(heard[..], media.samples[..heard.len()]);
}

#[test]
fn searching_while_offline_shows_the_offline_state_instead_of_an_error() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    harness.deezer().go_offline();

    type_text(&mut harness, "daft punk");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_OFFLINE), "{screen}");
    assert!(!screen.contains("unreachable"), "{screen}");
    let attempts = harness.deezer().refused_connections();

    type_text(&mut harness, "x");
    harness.press(KeyCode::Backspace);
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_OFFLINE), "{screen}");
    assert_eq!(harness.deezer().refused_connections(), attempts);
}

#[test]
fn search_results_appear_on_their_own_when_the_network_returns() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    harness.deezer().go_offline();
    type_text(&mut harness, "daft punk");
    harness.advance(PAUSE);

    harness.deezer().come_back_online();
    harness.advance(FIRST_RETRY);

    let screen = harness.screen();
    assert!(!screen.contains(SEARCH_OFFLINE), "{screen}");
    assert!(screen.contains("One More Time"), "{screen}");
}

#[test]
fn the_player_never_crashes_on_a_network_error() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    start_the_first_result_offline(&mut harness);

    for key in [KeyCode::Char(' '), KeyCode::Char('/'), KeyCode::Enter] {
        harness.press(key);
    }
    type_text(&mut harness, "anything");
    for _ in 0..10 {
        harness.advance(Duration::from_secs(30));
    }

    assert!(!harness.has_quit());
    let screen = harness.screen();
    assert!(screen.contains(OFFLINE), "{screen}");
}
