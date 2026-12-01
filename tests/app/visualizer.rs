use std::f32::consts::TAU;
use std::time::Duration;

use crate::playing::{TRACK_ID, play_first_result, serve_media};
use ratatui::crossterm::event::KeyCode;

use crate::support::{Harness, SAMPLE_RATE, SyntheticMedia, read_fixture, synthetic_media_of};

/// What the Visualizer's bars are drawn with, from an eighth of a row to a
/// full one.
pub(crate) const BAR_GLYPHS: &str = "▁▂▃▄▅▆▇█";

/// `seconds` of a 440 Hz tone, after `silent_seconds` of silence.
fn tone_after(silent_seconds: usize, seconds: usize) -> SyntheticMedia {
    let silent_frames = silent_seconds * SAMPLE_RATE as usize;
    synthetic_media_of(TRACK_ID, silent_seconds + seconds, |frame, _| {
        if frame < silent_frames {
            0
        } else {
            let phase = TAU * 440.0 * frame as f32 / SAMPLE_RATE as f32;
            (phase.sin() * 16_000.0) as i16
        }
    })
}

/// `seconds` of white noise, loud in every band.
pub(crate) fn noise(seconds: usize) -> SyntheticMedia {
    synthetic_media_of(TRACK_ID, seconds, noise_sample)
}

fn noise_sample(frame: usize, channel: usize) -> i16 {
    // A linear congruential generator: random enough to be heard as noise,
    // and the same on every run.
    let state = (frame * 2 + channel) as u32;
    let random = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) >> 16;
    (random as u16 as i32 - 32_768) as i16 / 2
}

fn play(harness: &mut Harness, media: SyntheticMedia) {
    let media_urls = String::from_utf8(read_fixture("media/get_url.json")).expect("UTF-8 fixture");
    serve_media(harness, &media_urls, media);
    play_first_result(harness);
}

fn bar_cells(harness: &Harness) -> usize {
    harness
        .screen()
        .chars()
        .filter(|&character| BAR_GLYPHS.contains(character))
        .count()
}

#[test]
fn the_bars_are_up_while_a_track_plays() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(0, 5));

    harness.advance(Duration::from_secs(1));

    assert!(bar_cells(&harness) > 0, "{}", harness.screen());
}

#[test]
fn the_bars_settle_to_rest_when_playback_is_paused() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(0, 5));
    harness.advance(Duration::from_secs(1));

    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_secs(1));

    assert_eq!(bar_cells(&harness), 0, "{}", harness.screen());

    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_millis(500));

    assert!(bar_cells(&harness) > 0, "{}", harness.screen());
}

#[test]
fn the_bars_are_at_rest_when_nothing_is_playing() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(0, 2));

    harness.advance(Duration::from_secs(3));

    let screen = harness.screen();
    assert!(screen.contains("Nothing is playing"), "{screen}");
    assert_eq!(bar_cells(&harness), 0, "{screen}");
}

#[test]
fn the_bars_follow_what_is_heard_not_what_is_handed_ahead_to_the_output() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(2, 3));

    // The output is fed ahead of what is heard, so the tone has already
    // been handed to it.
    harness.advance(Duration::from_millis(1500));
    assert_eq!(bar_cells(&harness), 0, "{}", harness.screen());

    harness.advance(Duration::from_secs(1));
    assert!(bar_cells(&harness) > 0, "{}", harness.screen());
}

/// `noise_seconds` of white noise, then `silent_seconds` of silence.
fn noise_then_silence(noise_seconds: usize, silent_seconds: usize) -> SyntheticMedia {
    let noise_frames = noise_seconds * SAMPLE_RATE as usize;
    synthetic_media_of(
        TRACK_ID,
        noise_seconds + silent_seconds,
        |frame, channel| {
            if frame < noise_frames {
                noise_sample(frame, channel)
            } else {
                0
            }
        },
    )
}

#[test]
fn the_bars_fall_back_gradually_rather_than_at_once() {
    let mut harness = Harness::launch();
    play(&mut harness, noise_then_silence(1, 4));
    harness.advance(Duration::from_secs(1));

    // The window analysed is already all silence, yet the bars are still
    // on their way down.
    harness.advance(Duration::from_millis(300));
    assert!(bar_cells(&harness) > 0, "{}", harness.screen());

    harness.advance(Duration::from_secs(2));
    assert_eq!(bar_cells(&harness), 0, "{}", harness.screen());
}

/// How many bars are drawn: runs of adjacent columns holding a bar glyph.
fn bars(harness: &Harness) -> usize {
    let screen = harness.screen();
    let rows: Vec<Vec<char>> = screen.lines().map(|line| line.chars().collect()).collect();
    let width = rows[0].len();
    let filled: Vec<bool> = (0..width)
        .map(|column| rows.iter().any(|row| BAR_GLYPHS.contains(row[column])))
        .collect();
    filled
        .iter()
        .enumerate()
        .filter(|&(column, &is_filled)| is_filled && (column == 0 || !filled[column - 1]))
        .count()
}

#[test]
fn a_wider_terminal_gets_more_bars() {
    let mut narrow = Harness::launch_with_size(80, 30);
    play(&mut narrow, noise(5));
    narrow.advance(Duration::from_secs(1));
    let mut wide = Harness::launch_with_size(160, 30);
    play(&mut wide, noise(5));
    wide.advance(Duration::from_secs(1));

    let (narrow_bars, wide_bars) = (bars(&narrow), bars(&wide));

    assert!(narrow_bars >= 10, "{}", narrow.screen());
    assert!(wide_bars > narrow_bars * 3 / 2, "{}", wide.screen());
}

#[test]
fn the_bars_follow_the_terminal_when_it_is_resized() {
    let mut harness = Harness::launch_with_size(80, 30);
    play(&mut harness, noise(5));
    harness.advance(Duration::from_secs(1));
    let before = bars(&harness);

    harness.resize(160, 30);

    assert!(bars(&harness) > before * 3 / 2, "{}", harness.screen());
}
