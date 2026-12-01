//! The desktop's Media Controls drive the player without the terminal.

use std::time::Duration;

use odn::deezer::TrackId;
use odn::media_controls::{Command, ShownTrack, State, Status};
use ratatui::crossterm::event::KeyCode;

use crate::cover::{PICTURE, cover_target, serve_search_with_cover};
use crate::mix::serve_track_and_mix;
use crate::playing::{TRACK_ID, play_first_result, recorded_media_urls, serve_media, serve_track};
use crate::support::{Harness, synthetic_media};

/// How far into the Track each jump the desktop was told of landed.
fn jumps(harness: &Harness) -> Vec<Duration> {
    harness
        .desktop()
        .seeks()
        .iter()
        .map(|position| position.elapsed)
        .collect()
}

/// Plays the first search result, with a Mix to follow it, and moves on to
/// the Mix's first Track, Aerodynamic.
fn play_into_a_mix(harness: &mut Harness) {
    serve_track(harness);
    serve_track_and_mix(harness);
    play_first_result(harness);
    harness.press(KeyCode::Char('n'));
}

#[test]
fn play_pause_from_the_media_controls_pauses_the_track_playing() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));

    harness.send_media_command(Command::PlayPause);

    assert!(harness.audio().is_paused());
}

#[test]
fn play_from_the_media_controls_resumes_a_paused_track() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    harness.press(KeyCode::Char(' '));

    harness.send_media_command(Command::Play);

    assert!(!harness.audio().is_paused());
}

#[test]
fn pause_from_the_media_controls_leaves_a_paused_track_paused() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    harness.press(KeyCode::Char(' '));

    harness.send_media_command(Command::Pause);

    assert!(harness.audio().is_paused());
}

#[test]
fn next_from_the_media_controls_moves_on_to_the_next_track() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);

    harness.send_media_command(Command::Next);

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
}

#[test]
fn previous_from_the_media_controls_restarts_a_track_played_for_a_while() {
    let mut harness = Harness::launch();
    play_into_a_mix(&mut harness);
    harness.advance(Duration::from_secs(4));

    harness.send_media_command(Command::Previous);

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(screen.contains("0:00"), "{screen}");
}

#[test]
fn the_media_controls_show_the_track_playing_with_its_artist_album_length_and_cover() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);
    play_first_result(&mut harness);

    let (state, _) = harness.desktop().shown().expect("something was shown");

    let cover_url = format!(
        "{}{}",
        harness.deezer().endpoints().images,
        cover_target(PICTURE)
    );
    assert_eq!(
        state,
        State {
            track: Some(ShownTrack {
                id: TrackId::new(TRACK_ID),
                title: "One More Time".to_owned(),
                artist: "Daft Punk".to_owned(),
                album: "Discovery".to_owned(),
                duration: Duration::from_secs(320),
                cover_url: Some(cover_url),
            }),
            status: Status::Playing,
        }
    );
}

#[test]
fn seeking_in_the_terminal_tells_the_media_controls_where_the_track_jumped_to() {
    let mut harness = Harness::launch();
    // Long enough to seek forward in.
    serve_media(
        &harness,
        &recorded_media_urls(),
        synthetic_media(TRACK_ID, 20),
    );
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));

    harness.press(KeyCode::Right);

    assert_eq!(jumps(&harness), [Duration::from_secs(6)]);
}

#[test]
fn previous_restarting_the_track_tells_the_media_controls_it_jumped_back_to_the_start() {
    let mut harness = Harness::launch();
    play_into_a_mix(&mut harness);
    harness.advance(Duration::from_secs(4));

    harness.press(KeyCode::Char('p'));

    assert_eq!(jumps(&harness), [Duration::ZERO]);
}

#[test]
fn pausing_shows_the_track_paused_where_it_stopped() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char(' '));

    let (state, position) = harness.desktop().shown().expect("something was shown");
    assert_eq!(
        (state.status, position.elapsed),
        (Status::Paused, Duration::from_secs(2))
    );
}

#[test]
fn before_anything_plays_the_media_controls_show_the_player_stopped_with_no_track() {
    let harness = Harness::launch();

    let (state, _) = harness.desktop().shown().expect("something was shown");

    assert_eq!(
        state,
        State {
            track: None,
            status: Status::Stopped,
        }
    );
}

#[test]
fn with_no_track_started_the_media_controls_start_nothing() {
    let mut harness = Harness::launch();

    harness.send_media_command(Command::Next);
    harness.send_media_command(Command::Previous);
    harness.send_media_command(Command::PlayPause);

    let (state, _) = harness.desktop().shown().expect("something was shown");
    assert_eq!(state.track, None);
    assert!(harness.audio().format().is_none());
}
