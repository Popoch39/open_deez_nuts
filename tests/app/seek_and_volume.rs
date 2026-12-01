use std::time::Duration;

use ratatui::crossterm::event::{KeyCode, KeyModifiers};

use crate::playing::{MEDIA_FILE, TRACK_ID, play_first_result, serve_media, serve_track};
use crate::support::{
    CHANNELS, Harness, Launch, SAMPLE_RATE, SyntheticMedia, TempDir, Upstream, read_fixture,
    synthetic_media, synthetic_mp3,
};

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

/// `media` from `position` on, as heard at `gain`.
fn assert_heard_from_at(harness: &Harness, media: &SyntheticMedia, position: Duration, gain: f32) {
    let heard = harness.audio().samples();
    assert!(!heard.is_empty(), "{}", harness.screen());
    let start = sample_at(position);
    let expected: Vec<f32> = media.samples[start..start + heard.len()]
        .iter()
        .map(|sample| sample * gain)
        .collect();
    assert_eq!(heard, expected);
}

fn footer(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned()
}

fn press_times(harness: &mut Harness, key: KeyCode, times: usize) {
    for _ in 0..times {
        harness.press(key);
    }
}

#[test]
fn minus_lowers_the_volume_of_what_is_heard_at_once() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    press_times(&mut harness, KeyCode::Char('-'), 10);

    let screen = harness.screen();
    assert!(screen.contains("50%"), "{screen}");
    // Half way down the scale is an eighth of the amplitude: loudness is
    // heard on a curve, not in a straight line.
    assert_heard_from_at(&harness, &media, Duration::from_secs(2), 0.125);
}

#[test]
fn plus_raises_the_volume_up_to_full() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);
    press_times(&mut harness, KeyCode::Char('-'), 4);
    assert!(harness.screen().contains("80%"), "{}", harness.screen());

    press_times(&mut harness, KeyCode::Char('+'), 6);

    let screen = harness.screen();
    assert!(screen.contains("100%"), "{screen}");
    assert_heard_from_at(&harness, &media, Duration::ZERO, 1.0);
}

#[test]
fn the_volume_goes_down_to_silence_and_no_further() {
    let mut harness = Harness::launch();
    serve_long_track(&harness);
    play_first_result(&mut harness);

    press_times(&mut harness, KeyCode::Char('-'), 25);
    harness.advance(Duration::from_secs(1));

    let screen = harness.screen();
    assert!(screen.contains(" 0%"), "{screen}");
    let heard = harness.audio().samples();
    assert!(!heard.is_empty());
    assert!(heard.iter().all(|&sample| sample == 0.0));
}

#[test]
fn the_volume_shows_and_changes_while_nothing_plays() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);
    assert!(harness.screen().contains("100%"), "{}", harness.screen());

    harness.press(KeyCode::Char('-'));

    let screen = harness.screen();
    assert!(screen.contains("Nothing is playing"), "{screen}");
    assert!(screen.contains("95%"), "{screen}");
}

#[test]
fn the_volume_is_remembered_between_launches() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);
    press_times(&mut harness, KeyCode::Char('-'), 10);

    let mut harness = Launch::signed_in().data_dir(harness.close()).start();
    let media = serve_long_track(&harness);
    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("50%"), "{screen}");
    assert_heard_from_at(&harness, &media, Duration::ZERO, 0.125);
}

#[test]
fn a_volume_that_cannot_be_remembered_says_so() {
    let data_dir = TempDir::new();
    // A directory where the volume should be stored makes it unusable.
    std::fs::create_dir_all(data_dir.path().join("odn").join("volume"))
        .expect("the blocking directory is created");
    let mut harness = Launch::signed_in().data_dir(data_dir).size(160, 30).start();
    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(screen.contains("100%"), "{screen}");
    assert!(screen.contains("could not read"), "{screen}");

    harness.press(KeyCode::Char('-'));

    let screen = harness.screen();
    assert!(screen.contains("95%"), "{screen}");
    assert!(screen.contains("not remembered"), "{screen}");
}

#[test]
fn plus_typed_with_shift_raises_the_volume() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);
    press_times(&mut harness, KeyCode::Char('-'), 2);

    harness.press_with(KeyCode::Char('+'), KeyModifiers::SHIFT);

    assert!(harness.screen().contains("95%"), "{}", harness.screen());
}

#[test]
fn the_footer_offers_seeking_and_the_volume() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);
    let idle = footer(&harness);
    assert!(idle.contains("+/- Volume"), "{idle}");
    assert!(!idle.contains("Seek"), "{idle}");

    serve_long_track(&harness);
    harness.press(KeyCode::Char('/'));
    play_first_result(&mut harness);

    let playing = footer(&harness);
    assert!(playing.contains("←→ Seek"), "{playing}");
    assert!(playing.contains("+/- Volume"), "{playing}");
}

#[test]
fn seeking_works_in_mp3_too() {
    let mut harness = Harness::launch();
    serve_media(
        &harness,
        &String::from_utf8(read_fixture("media/get_url_mp3_320_derived.json"))
            .expect("UTF-8 fixture"),
        synthetic_mp3(TRACK_ID, TRACK_SECONDS),
    );
    play_first_result(&mut harness);

    press_times(&mut harness, KeyCode::Right, 2);
    harness.advance(Duration::from_secs(1));

    let screen = harness.screen();
    assert!(screen.contains("0:11"), "{screen}");
    assert!(screen.contains("Playing"), "{screen}");
    assert!(!harness.audio().samples().is_empty());

    press_times(&mut harness, KeyCode::Right, 2);

    let screen = harness.screen();
    assert!(screen.contains("Nothing is playing"), "{screen}");
}
