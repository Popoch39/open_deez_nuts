use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::Color;

use crate::cover::{PICTURE, PLACEHOLDER, RED, serve_cover, serve_search_with_cover};
use crate::mix::serve_track_and_mix;
use crate::playing::{play_first_result, recorded_media_urls, serve_media, serve_track};
use crate::support::Harness;
use crate::visual_language::{assert_no_borders, luminance, position_of};
use crate::visualizer::{BAR_GLYPHS, noise};

/// What marks the elapsed position on the progress line.
pub(crate) const KNOB: &str = "●";
/// What the progress line is drawn with on both sides of the knob.
const LINE: &str = "─";
const TITLE: &str = "One More Time";
const ARTIST: &str = "Daft Punk";
const ALBUM: &str = "Discovery";
const PLAYING: &str = "\u{f04b} Playing";
const PAUSED: &str = "\u{f04c} Paused";

/// Where the knob of the progress line is, as (column, row).
pub(crate) fn knob(harness: &Harness) -> (u16, u16) {
    position_of(harness, KNOB)
}

/// Plays noise, loud enough to raise every bar of the Visualizer, under a
/// red Cover.
fn play_under_a_red_cover(harness: &mut Harness) {
    serve_media(harness, &recorded_media_urls(), noise(5));
    serve_search_with_cover(harness, PICTURE);
    serve_cover(harness, PICTURE, RED);
    play_first_result(harness);
    harness.advance(Duration::from_secs(1));
}

/// The columns and rows the red Cover covers, as (left, right, top, bottom),
/// all inclusive; `None` when none of it is on screen.
fn cover_bounds(harness: &Harness) -> Option<(u16, u16, u16, u16)> {
    let [red, green, blue] = RED;
    let color = Color::Rgb(red, green, blue);
    let (width, height) = harness.size();
    let cells: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| harness.cell(x, y).bg == color)
        .collect();
    Some((
        cells.iter().map(|&(x, _)| x).min()?,
        cells.iter().map(|&(x, _)| x).max()?,
        cells.iter().map(|&(_, y)| y).min()?,
        cells.iter().map(|&(_, y)| y).max()?,
    ))
}

/// Asserts that `text` sits in the middle of the screen's width, give or take
/// the column that an odd width leaves over; returns its row.
fn assert_centred(harness: &Harness, text: &str) -> u16 {
    let (width, _) = harness.size();
    let (x, y) = position_of(harness, text);
    let middle = 2 * x + text.chars().count() as u16;
    assert!(
        middle.abs_diff(width) <= 2,
        "{text:?} starts at column {x}\n{}",
        harness.screen()
    );
    y
}

/// Cells of the Visualizer's bars, outside the Cover.
fn bar_cells(harness: &Harness) -> usize {
    let [red, green, blue] = RED;
    let cover = Color::Rgb(red, green, blue);
    let (width, height) = harness.size();
    (0..height)
        .flat_map(|y| (0..width).map(move |x| harness.cell(x, y)))
        .filter(|cell| cell.bg != cover && cell.symbol().chars().any(|c| BAR_GLYPHS.contains(c)))
        .count()
}

#[test]
fn closing_the_search_at_launch_shows_the_empty_playback_screen_and_its_footer() {
    let mut harness = Harness::launch();

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(screen.contains("Now Playing"), "{screen}");
    assert!(screen.contains("Nothing is playing"), "{screen}");
    assert!(screen.contains("q Quit"), "{screen}");
}

#[test]
fn nothing_playing_shows_a_centred_empty_state_that_tells_how_to_start() {
    let mut harness = Harness::launch_with_size(120, 40);

    harness.press(KeyCode::Esc);

    let placeholder = assert_centred(&harness, PLACEHOLDER);
    let nothing = assert_centred(&harness, "Nothing is playing");
    let hint = assert_centred(&harness, "Press / to search");
    assert!(
        placeholder < nothing && nothing < hint,
        "{}",
        harness.screen()
    );
    assert_no_borders(&harness);
}

#[test]
fn the_cover_is_centred_with_the_details_centred_below_it() {
    let mut harness = Harness::launch_with_size(120, 40);

    play_under_a_red_cover(&mut harness);

    let (left, right, _, bottom) = cover_bounds(&harness).expect("the Cover is drawn");
    assert!(
        (left + right + 1).abs_diff(120) <= 1,
        "the Cover spans columns {left} to {right}\n{}",
        harness.screen()
    );
    let title = assert_centred(&harness, TITLE);
    let artist = assert_centred(&harness, ARTIST);
    let album = assert_centred(&harness, ALBUM);
    assert!(bottom < title && title < artist && artist < album);
}

#[test]
fn the_progress_line_has_the_times_at_its_ends_and_a_knob_that_follows_the_clock() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    let (start, row) = knob(&harness);
    let line = harness
        .screen()
        .lines()
        .nth(usize::from(row))
        .unwrap_or_default()
        .to_owned();
    let (elapsed, total) = (line.find("0:00"), line.find("0:05"));
    assert!(elapsed.is_some() && total.is_some(), "{line}");
    let knob_byte = line.find(KNOB).unwrap_or_default();
    assert!(
        elapsed < Some(knob_byte) && Some(knob_byte) < total,
        "{line}"
    );

    harness.advance(Duration::from_secs(2));

    let (later, later_row) = knob(&harness);
    assert_eq!(later_row, row);
    assert!(later > start, "{}", harness.screen());
    let line = harness
        .screen()
        .lines()
        .nth(usize::from(row))
        .unwrap_or_default()
        .to_owned();
    assert!(line.contains("0:02"), "{line}");
}

#[test]
fn the_progress_line_is_in_the_accent_up_to_the_knob_and_muted_after_it() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(2));

    let (x, y) = knob(&harness);
    let (width, _) = harness.size();
    let line_cells = |columns: Vec<u16>| -> Vec<Color> {
        columns
            .into_iter()
            .map(|column| harness.cell(column, y))
            .take_while(|cell| cell.symbol() == LINE)
            .map(|cell| cell.fg)
            .collect()
    };
    let before = line_cells((0..x).rev().collect());
    let after = line_cells((x + 1..width).collect());
    let screen = harness.screen();
    assert!(before.len() > 2 && after.len() > 2, "{screen}");
    let muted = after[0];
    assert!(after.iter().all(|&colour| colour == muted), "{after:?}");
    assert!(before.iter().all(|&colour| colour != muted), "{before:?}");
    // The gradient brightens towards the knob, which carries the accent.
    assert_eq!(before[0], harness.cell(x, y).fg);
    assert!(luminance(before[0]) > luminance(muted));
    assert!(luminance(before[0]) > luminance(before[before.len() - 1]));
}

#[test]
fn the_state_sits_just_above_the_progress_line() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    let (_, progress) = knob(&harness);

    let (_, playing) = position_of(&harness, PLAYING);
    assert!(progress - playing <= 2, "{}", harness.screen());

    harness.press(KeyCode::Char(' '));

    let (_, paused) = position_of(&harness, PAUSED);
    assert_eq!(paused, playing, "{}", harness.screen());
}

#[test]
fn the_next_track_and_the_volume_stay_on_screen() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);

    play_first_result(&mut harness);

    let screen = harness.screen();
    let next = screen
        .lines()
        .find(|line| line.contains("Next"))
        .unwrap_or_default();
    assert!(next.contains("Aerodynamic"), "{screen}");
    assert!(
        screen.contains('%'),
        "the volume is not on screen\n{screen}"
    );
}

#[test]
fn a_shorter_terminal_loses_the_visualizer_before_the_cover_shrinks() {
    let mut harness = Harness::launch_with_size(100, 45);
    play_under_a_red_cover(&mut harness);
    assert!(bar_cells(&harness) > 0, "{}", harness.screen());
    let (_, _, top, bottom) = cover_bounds(&harness).expect("the Cover is drawn");
    let full = bottom - top;

    let mut shrunk = false;
    for height in (16..45).rev() {
        harness.resize(100, height);

        let screen = harness.screen();
        assert!(screen.contains(TITLE), "{height} rows\n{screen}");
        assert!(screen.contains(KNOB), "{height} rows\n{screen}");
        assert!(screen.contains(PLAYING), "{height} rows\n{screen}");
        let (_, _, top, bottom) = cover_bounds(&harness).expect("the Cover is drawn");
        if bottom - top < full {
            shrunk = true;
            assert_eq!(bar_cells(&harness), 0, "{height} rows\n{screen}");
        }
    }
    assert!(shrunk, "the Cover never shrank");
}

#[test]
fn a_terminal_below_the_minimum_size_asks_for_more_room() {
    let harness = Harness::launch_with_size(40, 10);

    let screen = harness.screen();
    assert!(screen.contains("Terminal too small"), "{screen}");
    assert!(!screen.contains("Now Playing"), "{screen}");
}

#[test]
fn the_layout_follows_the_terminal_when_it_is_resized() {
    let mut harness = Harness::launch();

    harness.resize(40, 10);
    assert!(harness.screen().contains("Terminal too small"));

    harness.resize(120, 40);
    let screen = harness.screen();
    assert!(screen.contains("Now Playing"), "{screen}");
    let volume_row = screen.lines().nth(38).unwrap_or_default();
    assert!(volume_row.trim_end().ends_with('%'), "{screen}");
    assert_no_borders(&harness);
}

#[test]
fn nothing_plays_on_its_own_after_launch() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);

    harness.advance(Duration::from_secs(60));

    assert!(harness.screen().contains("Nothing is playing"));
    assert!(harness.audio().samples().is_empty());
}
