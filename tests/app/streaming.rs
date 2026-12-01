//! Playing a Track while its media is still arriving from the CDN.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::playing::{MEDIA_FILE, TRACK_ID, play_first_result, serve_track};
use crate::support::{CHANNELS, Harness, SAMPLE_RATE, SyntheticMedia, Upstream, synthetic_media};

const TRACK_SECONDS: usize = 20;
/// What the CDN sends of the media before holding back the rest: about
/// eight seconds of audio, out of twenty.
const FIRST_PART: usize = 256 * 1024;
/// The size of the chunks the media is encrypted in, the only places a
/// download can resume from.
const CHUNK: usize = 2048;
/// How long the player waits before its first retry.
const FIRST_RETRY: Duration = Duration::from_secs(2);

fn serve_long_track(harness: &Harness) -> SyntheticMedia {
    serve_track(harness);
    let media = synthetic_media(TRACK_ID, TRACK_SECONDS);
    harness
        .deezer()
        .serve_body(Upstream::Cdn, "GET", MEDIA_FILE, media.encrypted.clone());
    media
}

/// Plays the first result while the CDN holds back all but the first part
/// of its media, and waits until it is heard.
fn play_with_the_rest_held_back(harness: &mut Harness) {
    harness
        .deezer()
        .hold_after(Upstream::Cdn, "GET", MEDIA_FILE, FIRST_PART);
    play_first_result(harness);
    harness.wait_until(|harness| !harness.audio().samples().is_empty());
}

/// Lets the rest of the media arrive before the clock moves on.
fn release_the_rest(harness: &mut Harness) {
    harness.deezer().release(Upstream::Cdn, "GET", MEDIA_FILE);
    harness.advance(Duration::ZERO);
}

fn sample_at(position: Duration) -> usize {
    (position.as_secs_f64() * f64::from(SAMPLE_RATE)).round() as usize * CHANNELS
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
fn a_track_plays_before_all_of_its_media_has_arrived() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);

    play_with_the_rest_held_back(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Playing"), "{screen}");
    assert!(!screen.contains("Loading"), "{screen}");
    assert_heard_from(&harness, &media, Duration::ZERO);
}

#[test]
fn playback_waits_for_media_still_arriving_and_carries_on_without_a_gap() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_with_the_rest_held_back(&mut harness);

    harness.advance(Duration::from_secs(15));

    let heard = harness.audio().samples();
    assert!(heard.len() < sample_at(Duration::from_secs(10)));
    let screen = harness.screen();
    assert!(!screen.contains("0:15"), "{screen}");

    release_the_rest(&mut harness);
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    assert_eq!(harness.audio().samples(), media.samples);
}

#[test]
fn seeking_past_what_has_arrived_plays_from_there_once_it_has() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_with_the_rest_held_back(&mut harness);

    for _ in 0..3 {
        harness.press(KeyCode::Right);
    }
    release_the_rest(&mut harness);
    harness.advance(Duration::from_secs(1));

    assert_heard_from(&harness, &media, Duration::from_secs(15));
}

#[test]
fn seeking_back_while_the_rest_is_arriving_plays_from_there() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    play_with_the_rest_held_back(&mut harness);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Left);
    harness.advance(Duration::from_secs(1));

    assert_heard_from(&harness, &media, Duration::ZERO);
}

#[test]
fn a_download_cut_by_the_network_resumes_where_it_stopped() {
    let mut harness = Harness::launch();
    let media = serve_long_track(&harness);
    harness
        .deezer()
        .cut_after(Upstream::Cdn, "GET", MEDIA_FILE, FIRST_PART);
    play_first_result(&mut harness);
    assert!(
        !harness.audio().samples().is_empty(),
        "{}",
        harness.screen()
    );
    assert_eq!(harness.deezer().requests(Upstream::Cdn).len(), 1);

    harness.advance(FIRST_RETRY);

    let requests = harness.deezer().requests(Upstream::Cdn);
    assert_eq!(requests.len(), 2);
    let range = requests[1].header("range").expect("the rest was asked for");
    let resumed_at: usize = range
        .strip_prefix("bytes=")
        .and_then(|range| range.strip_suffix('-'))
        .and_then(|start| start.parse().ok())
        .unwrap_or_else(|| panic!("not a range from a position: {range}"));
    assert!(resumed_at > 0 && resumed_at <= FIRST_PART, "{range}");
    assert_eq!(resumed_at % CHUNK, 0, "{range}");
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));
    assert_eq!(harness.audio().samples(), media.samples);
}
