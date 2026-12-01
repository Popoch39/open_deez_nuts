use std::f32::consts::TAU;
use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::Color;

use crate::playing::{TRACK_ID, play_first_result, serve_media};
use crate::support::{Harness, SAMPLE_RATE, SyntheticMedia, read_fixture, synthetic_media_of};
use crate::visual_language::luminance;

/// What the Visualizer draws with, from an eighth of a row to a full one.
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

/// A cell the Visualizer drew, as (column, row, colour).
pub(crate) type Drawn = (u16, u16, Color);

pub(crate) fn drawn(harness: &Harness) -> Vec<Drawn> {
    let (width, height) = harness.size();
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter_map(|(x, y)| {
            let cell = harness.cell(x, y);
            BAR_GLYPHS
                .contains(cell.symbol())
                .then_some((x, y, cell.fg))
        })
        .collect()
}

/// The row the bars rise from: their gradient starts from the accent
/// there, so it is the lowest row drawn in the brightest colour.
pub(crate) fn baseline(harness: &Harness) -> u16 {
    let cells = drawn(harness);
    let brightest = cells
        .iter()
        .map(|&(_, _, colour)| luminance(colour))
        .fold(f32::MIN, f32::max);
    cells
        .iter()
        .filter(|&&(_, _, colour)| luminance(colour) == brightest)
        .map(|&(_, row, _)| row)
        .max()
        .unwrap_or_else(|| panic!("no Visualizer\n{}", harness.screen()))
}

/// The cells drawn above `baseline` and on it, and those below it.
fn split_at(harness: &Harness, baseline: u16) -> (Vec<Drawn>, Vec<Drawn>) {
    drawn(harness)
        .into_iter()
        .partition(|&(_, row, _)| row <= baseline)
}

fn colour_at(cells: &[Drawn], column: u16, row: u16) -> Option<Color> {
    cells
        .iter()
        .find(|&&(x, y, _)| (x, y) == (column, row))
        .map(|&(_, _, colour)| colour)
}

/// Asserts that bars stand above the baseline and their reflection hangs
/// below it, shorter in every column.
fn assert_bars_and_reflection(harness: &Harness) {
    let screen = harness.screen();
    let (bars, reflection) = split_at(harness, baseline(harness));
    assert!(!bars.is_empty(), "no bars\n{screen}");
    assert!(!reflection.is_empty(), "no reflection\n{screen}");
    let height =
        |cells: &[Drawn], column: u16| cells.iter().filter(|&&(x, _, _)| x == column).count();
    for &(column, _, _) in &reflection {
        assert!(
            height(&reflection, column) < height(&bars, column),
            "the reflection in column {column} is not shorter than its bar\n{screen}"
        );
    }
}

#[test]
fn the_bars_rise_from_a_baseline_over_a_shorter_reflection_while_a_track_plays() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(0, 5));

    harness.advance(Duration::from_secs(1));

    assert_bars_and_reflection(&harness);
}

#[test]
fn the_reflection_is_darker_than_the_bars_and_the_bars_fade_towards_their_top() {
    let mut harness = Harness::launch();
    play(&mut harness, noise(5));

    harness.advance(Duration::from_secs(1));

    let screen = harness.screen();
    let baseline = baseline(&harness);
    let (bars, reflection) = split_at(&harness, baseline);
    for &(column, row, colour) in &reflection {
        let above = colour_at(&bars, column, 2 * baseline + 1 - row)
            .unwrap_or_else(|| panic!("no bar over the reflection at {column}, {row}\n{screen}"));
        assert!(
            luminance(colour) < luminance(above),
            "the reflection at {column}, {row} is not darker than its bar\n{screen}"
        );
    }
    // Full blocks above the baseline are bars rather than peak caps.
    let (column, row, colour) = *bars
        .iter()
        .filter(|&&(x, y, _)| y < baseline && harness.cell(x, y).symbol() == "█")
        .min_by_key(|&&(_, row, _)| row)
        .unwrap_or_else(|| panic!("the bars are one row high\n{screen}"));
    assert_ne!(
        Some(colour),
        colour_at(&bars, column, baseline),
        "the bar at {column}, {row} has the colour of its baseline\n{screen}"
    );
}

#[test]
fn the_bars_settle_to_rest_when_playback_is_paused() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(0, 5));
    harness.advance(Duration::from_secs(1));

    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_secs(1));

    assert_eq!(drawn(&harness), [], "{}", harness.screen());

    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_millis(500));

    assert_bars_and_reflection(&harness);
}

#[test]
fn the_bars_are_at_rest_when_nothing_is_playing() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(0, 2));

    harness.advance(Duration::from_secs(3));

    let screen = harness.screen();
    assert!(screen.contains("Nothing is playing"), "{screen}");
    assert_eq!(drawn(&harness), [], "{screen}");
}

#[test]
fn the_bars_follow_what_is_heard_not_what_is_handed_ahead_to_the_output() {
    let mut harness = Harness::launch();
    play(&mut harness, tone_after(2, 3));

    // The output is fed ahead of what is heard, so the tone has already
    // been handed to it.
    harness.advance(Duration::from_millis(1500));
    assert_eq!(drawn(&harness), [], "{}", harness.screen());

    harness.advance(Duration::from_secs(1));
    assert_bars_and_reflection(&harness);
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
    let baseline = baseline(&harness);
    let on_baseline = |harness: &Harness| {
        drawn(harness)
            .iter()
            .filter(|&&(_, row, _)| row == baseline)
            .count()
    };

    // The window analysed is already all silence, yet the bars are still
    // on their way down.
    harness.advance(Duration::from_millis(300));
    assert!(on_baseline(&harness) > 0, "{}", harness.screen());

    harness.advance(Duration::from_secs(2));
    assert_eq!(drawn(&harness), [], "{}", harness.screen());
}

/// The highest row drawn in each column above `baseline`, by column.
fn tops(harness: &Harness, baseline: u16) -> Vec<(u16, u16)> {
    let mut tops: Vec<(u16, u16)> = Vec::new();
    for (column, row, _) in drawn(harness) {
        if row >= baseline {
            continue;
        }
        match tops.iter_mut().find(|(x, _)| *x == column) {
            Some((_, top)) => *top = (*top).min(row),
            None => tops.push((column, row)),
        }
    }
    tops
}

#[test]
fn peak_caps_stay_above_the_bars_after_a_burst_then_come_down() {
    let mut harness = Harness::launch();
    play(&mut harness, noise_then_silence(1, 4));
    harness.advance(Duration::from_secs(1));
    let baseline = baseline(&harness);

    harness.advance(Duration::from_millis(400));

    // The bars have fallen most of the way, the caps are held where they
    // peaked: a blank row separates them from what is left of the bars.
    let screen = harness.screen();
    let held = tops(&harness, baseline);
    let floating = held
        .iter()
        .filter(|&&(column, top)| harness.cell(column, top + 1).symbol() == " ")
        .count();
    assert!(floating > 0, "no cap above its bar\n{screen}");

    harness.advance(Duration::from_millis(400));

    let screen = harness.screen();
    let fallen = tops(&harness, baseline);
    assert!(
        held.iter().all(|&(column, top)| fallen
            .iter()
            .find(|&&(x, _)| x == column)
            .is_none_or(|&(_, now)| now >= top)),
        "a cap went up in silence\n{screen}"
    );
    assert!(
        fallen.iter().map(|&(_, top)| baseline - top).sum::<u16>()
            < held.iter().map(|&(_, top)| baseline - top).sum::<u16>(),
        "the caps did not come down\n{screen}"
    );

    harness.advance(Duration::from_secs(2));
    assert_eq!(drawn(&harness), [], "{}", harness.screen());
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
