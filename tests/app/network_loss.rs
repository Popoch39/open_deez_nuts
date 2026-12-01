//! Losing the network, and getting it back.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::listens::{accept_listens, listens};
use crate::mix::{
    AROUND_THE_WORLD, MIX_CALL, next_line, serve_media_of, serve_refill, serve_track_and_mix,
    starts_with_samples_of,
};
use crate::playing::{PAUSE, TRACK_ID, TRACK_SECONDS, play_first_result, serve_track};
use odn::deezer::Timeouts;

use crate::support::{Harness, Launch, Upstream};

/// The playback screen's indicator.
const OFFLINE: &str = "Offline";
/// What the search popup says instead of results while offline.
const SEARCH_OFFLINE: &str = "Results will appear once Deezer is reachable again";
/// How long the player waits before its first retry.
const FIRST_RETRY: Duration = Duration::from_secs(2);
/// Long enough for every request held back by the rate limit to be sent.
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);
/// Short enough for a test to wait them out, in real time: the HTTP
/// client's timers do not follow the injected clock.
const STALL_TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_millis(200),
    read: Duration::from_millis(200),
};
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

#[test]
fn a_mix_plays_on_through_an_outage_and_the_queue_carries_on_once_the_network_returns() {
    let mut harness = Harness::launch();
    let aerodynamic = serve_track_and_mix(&harness);
    let around_the_world = serve_media_of(&harness, AROUND_THE_WORLD);
    play_first_result(&mut harness);
    serve_refill(&harness);
    harness.deezer().go_offline();

    // The Track started ends; the next one was already in memory.
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    let screen = harness.screen();
    assert!(screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(screen.contains("Playing"), "{screen}");
    assert!(next_line(&harness).contains("Around the World"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));

    harness.advance(Duration::from_secs(10));
    harness.deezer().come_back_online();
    harness.advance(Duration::from_secs(5));

    let screen = harness.screen();
    assert!(!screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(screen.contains("0:15"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));

    // Aerodynamic ends: the Queue goes on where it was, extended meanwhile.
    harness.advance(Duration::from_secs(16));

    let screen = harness.screen();
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(!screen.contains("Loading"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &around_the_world
    ));
    assert!(next_line(&harness).contains("Digital Love"), "{screen}");
}

#[test]
fn a_queued_track_reached_while_offline_waits_then_plays_from_its_start() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    let around_the_world = serve_media_of(&harness, AROUND_THE_WORLD);
    play_first_result(&mut harness);
    harness.deezer().go_offline();
    harness.press(KeyCode::Char('n'));

    harness.press(KeyCode::Char('n'));

    let screen = harness.screen();
    assert!(screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(screen.contains("Loading"), "{screen}");
    assert!(!screen.contains("unreachable"), "{screen}");

    harness.deezer().come_back_online();
    // Long enough for the retry and for the rate limit, which the skips
    // and their Listens have used up.
    harness.advance(RATE_LIMIT_WINDOW);

    let screen = harness.screen();
    assert!(!screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &around_the_world
    ));
}

#[test]
fn a_mix_that_could_not_be_fetched_is_asked_again_once_the_network_returns() {
    let mut harness = Harness::launch();
    let aerodynamic = serve_track_and_mix(&harness);
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", MIX_CALL);
    play_first_result(&mut harness);
    harness.deezer().go_offline();
    harness
        .deezer()
        .release(Upstream::PrivateApi, "POST", MIX_CALL);

    // The Queue runs out while the Mix cannot be fetched.
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));
    let screen = harness.screen();
    assert!(screen.contains(OFFLINE), "{screen}");

    harness.deezer().come_back_online();
    harness.advance(FIRST_RETRY * 2);

    let screen = harness.screen();
    assert!(!screen.contains(OFFLINE), "{screen}");
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
}

#[test]
fn a_stream_key_out_of_reach_shows_offline_and_is_retried() {
    let mut harness = Launch::signed_in()
        .web_player_served()
        .size(200, 30)
        .start();
    let media = serve_track(&harness);

    start_the_first_result_offline(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains(OFFLINE), "{screen}");
    assert!(!screen.contains("Deezer changed"), "{screen}");

    harness.deezer().come_back_online();
    harness.advance(FIRST_RETRY);

    let screen = harness.screen();
    assert!(!screen.contains(OFFLINE), "{screen}");
    assert!(starts_with_samples_of(&harness.audio().samples(), &media));
}

#[test]
fn a_listen_due_while_offline_waits_and_is_reported_once_the_network_returns() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.deezer().go_offline();
    harness.press(KeyCode::Char('/'));
    type_text(&mut harness, "x");
    harness.press(KeyCode::Backspace);
    harness.advance(PAUSE);
    harness.press(KeyCode::Esc);

    // The Track ends while Deezer is out of reach.
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64));
    assert!(harness.screen().contains(OFFLINE));

    harness.deezer().come_back_online();
    harness.advance(RATE_LIMIT_WINDOW);

    let listens = listens(&harness);
    assert_eq!(listens.len(), 1, "{listens:?}");
    assert_eq!(listens[0]["media"]["id"], TRACK_ID.to_string());
}

#[test]
fn a_connection_that_stops_answering_is_taken_for_a_lost_network() {
    let mut harness = Launch::signed_in().timeouts(STALL_TIMEOUTS).start();
    serve_track(&harness);
    harness
        .deezer()
        .stall(Upstream::PublicApi, "GET", "/search/track?q=daft+punk");

    type_text(&mut harness, "daft punk");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(screen.contains(SEARCH_OFFLINE), "{screen}");
    assert!(!screen.contains("unreachable"), "{screen}");
}
