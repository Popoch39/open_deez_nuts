use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::playing::{MEDIA_FILE, TRACK_ID, play_first_result, serve_track};
use crate::support::{CHANNELS, Harness, SAMPLE_RATE, SyntheticMedia, Upstream, synthetic_media};

const TRACK_SECONDS: usize = 20;
/// What the elapsed part of the progress bar is drawn with.
const PROGRESS: char = '━';

/// Serves a Track long enough to seek around in.
fn serve_long_track(harness: &Harness) -> SyntheticMedia {
    serve_track(harness);
    let media = synthetic_media(TRACK_ID, TRACK_SECONDS);
    harness
        .deezer()
        .serve_body(Upstream::Cdn, "GET", MEDIA_FILE, media.encrypted.clone());
    media
}

/// Where `position` in the Track starts among its samples.
fn sample_at(position: Duration) -> usize {
    (position.as_secs_f64() * f64::from(SAMPLE_RATE)).round() as usize * CHANNELS
}

fn progress_cells(harness: &Harness) -> usize {
    harness
        .screen()
        .chars()
        .filter(|&character| character == PROGRESS)
        .count()
}

/// Asserts that what was heard since the last seek is the Track from
/// `position` on.
fn assert_heard_from(harness: &Harness, media: &SyntheticMedia, position: Duration) {
    let heard = harness.audio().samples();
    assert!(!heard.is_empty(), "{}", harness.screen());
    let start = sample_at(position);
    assert_eq!(heard[..], media.samples[start..start + heard.len()]);
}

#[test]
fn right_seeks_forward_and_the_elapsed_time_follows() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Right);

    let screen = harness.screen();
    assert!(screen.contains("0:07"), "{screen}");
    assert_heard_from(&harness, &media, Duration::from_secs(7));
}

#[test]
fn left_seeks_backward_and_the_progress_bar_follows() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(12));
    let progress_before = progress_cells(&harness);

    harness.press(KeyCode::Left);

    let screen = harness.screen();
    assert!(screen.contains("0:07"), "{screen}");
    assert!(progress_cells(&harness) < progress_before, "{screen}");
    assert_heard_from(&harness, &media, Duration::from_secs(7));
}

#[test]
fn vim_keys_seek_too() {
    let mut harness = Harness::launch();
    serve_long_track(&harness);
    play_first_result(&mut harness);

    harness.press(KeyCode::Char('l'));
    harness.press(KeyCode::Char('l'));
    harness.press(KeyCode::Char('h'));

    let screen = harness.screen();
    assert!(screen.contains("0:05"), "{screen}");
}

#[test]
fn playback_goes_on_from_exactly_where_it_was_moved_to() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);
    // Off the boundaries of the media's packets.
    harness.advance(Duration::from_millis(1250));

    harness.press(KeyCode::Right);
    harness.advance(Duration::from_secs(3));

    let screen = harness.screen();
    assert!(screen.contains("0:09"), "{screen}");
    let heard = harness.audio().samples();
    assert!(heard.len() >= sample_at(Duration::from_secs(3)));
    assert_heard_from(&harness, &media, Duration::from_millis(6250));
}

#[test]
fn seeking_before_the_start_lands_on_the_start() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Left);

    let screen = harness.screen();
    assert!(screen.contains("0:00"), "{screen}");
    assert!(screen.contains("One More Time"), "{screen}");
    assert_heard_from(&harness, &media, Duration::from_secs(0));
}

#[test]
fn seeking_past_the_end_ends_the_track() {
    let mut harness = Harness::launch();
    serve_long_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(17));
    let heard_before = harness.audio().samples().len();

    harness.press(KeyCode::Right);

    let screen = harness.screen();
    assert!(screen.contains("Nothing is playing"), "{screen}");
    assert!(harness.audio().is_stopped());
    harness.advance(Duration::from_secs(1));
    assert_eq!(harness.audio().samples().len(), heard_before);
}

#[test]
fn seeking_while_paused_stays_paused() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);
    harness.press(KeyCode::Char(' '));

    harness.press(KeyCode::Right);
    harness.advance(Duration::from_secs(2));

    let screen = harness.screen();
    assert!(screen.contains("Paused"), "{screen}");
    assert!(screen.contains("0:05"), "{screen}");
    assert!(harness.audio().is_paused());

    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_secs(1));

    assert!(harness.screen().contains("0:06"), "{}", harness.screen());
    assert_heard_from(&harness, &media, Duration::from_secs(5));
}
