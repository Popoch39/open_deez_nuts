//! The accent colour follows the Cover of what is playing.

use std::time::Duration;

use odn::ui::accent_of;
use ratatui::crossterm::event::KeyCode;
use ratatui::style::Color;

use crate::cover::{
    AERODYNAMIC_PICTURE, BLUE, PICTURE, RED, cover_of, serve_cover, serve_search_with_cover,
};
use crate::mix::serve_track_and_mix;
use crate::playback_screen::KNOB;
use crate::playing::{
    PAUSE, TRACK_SECONDS, play_first_result, recorded_media_urls, serve_media, serve_track,
};
use crate::search::selection_tint;
use crate::support::Harness;
use crate::visual_language::position_of;
use crate::visualizer::{baseline, drawn, noise};

const TOKYO_NIGHT_BLUE: Color = Color::Rgb(0x7a, 0xa2, 0xf7);
/// What marks the Track now playing wherever it is listed.
const PLAYING: &str = "●";
const SEARCH_TITLE: &str = "\u{f002} Search";
const QUEUE_TITLE: &str = "\u{f03a} Queue";

/// Whether `tint` leans towards red rather than blue.
fn leans_red(tint: Color) -> bool {
    let Color::Rgb(red, _, blue) = tint else {
        panic!("{tint:?} is not a true colour");
    };
    red > blue
}

/// The accent a Cover of a single `color` gives, from the pure extraction
/// tested on its own.
fn accent_of_cover(color: [u8; 3]) -> Color {
    let cover = image::load_from_memory(&cover_of(color)).expect("a PNG decodes");
    accent_of(&cover)
}

/// Foreground colours of the cells drawn with any of `symbols`.
fn colours_of(harness: &Harness, symbols: &[&str]) -> Vec<Color> {
    let (width, height) = harness.size();
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| harness.cell(x, y))
        .filter(|cell| symbols.contains(&cell.symbol()))
        .map(|cell| cell.fg)
        .collect()
}

/// Asserts that some cells are drawn with `symbols` and all in `colour`.
fn assert_drawn_in(harness: &Harness, symbols: &[&str], colour: Color) {
    let colours = colours_of(harness, symbols);
    assert!(!colours.is_empty(), "no {symbols:?}\n{}", harness.screen());
    assert!(
        colours.iter().all(|&drawn| drawn == colour),
        "{symbols:?} drawn in {colours:?}, not {colour:?}\n{}",
        harness.screen()
    );
}

#[test]
fn the_visualizer_and_the_progress_bar_take_the_accent_of_the_cover() {
    let mut harness = Harness::launch();
    serve_media(&harness, &recorded_media_urls(), noise(5));
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(1));

    let accent = accent_of_cover(RED);
    assert_ne!(accent, TOKYO_NIGHT_BLUE);
    assert_drawn_in(&harness, &[KNOB], accent);
    // The Visualizer's gradient starts from the accent at its baseline.
    let baseline = baseline(&harness);
    let on_baseline: Vec<Color> = drawn(&harness)
        .into_iter()
        .filter(|&(_, row, _)| row == baseline)
        .map(|(_, _, colour)| colour)
        .collect();
    assert!(!on_baseline.is_empty(), "{}", harness.screen());
    assert!(
        on_baseline.iter().all(|&colour| colour == accent),
        "{on_baseline:?}\n{}",
        harness.screen()
    );
}

#[test]
fn the_selection_takes_the_accent_of_the_cover() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    play_first_result(&mut harness);

    harness.press(KeyCode::Char('/'));

    assert_drawn_in(&harness, &[PLAYING], accent_of_cover(RED));
    assert!(leans_red(selection_tint(&harness)), "{}", harness.screen());
}

#[test]
fn the_popup_titles_take_the_accent_of_the_cover() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));
    let accent = accent_of_cover(RED);

    harness.press(KeyCode::Char('/'));
    let (x, y) = position_of(&harness, SEARCH_TITLE);
    assert_eq!(harness.cell(x, y).fg, accent, "{}", harness.screen());

    harness.press(KeyCode::Esc);
    harness.press(KeyCode::Char('u'));
    let (x, y) = position_of(&harness, QUEUE_TITLE);
    assert_eq!(harness.cell(x, y).fg, accent, "{}", harness.screen());
}

#[test]
fn the_accent_is_the_default_blue_when_nothing_is_playing() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }

    harness.advance(PAUSE);

    assert!(!leans_red(selection_tint(&harness)), "{}", harness.screen());
    assert!(colours_of(&harness, &[PLAYING]).is_empty());
}

#[test]
fn the_accent_is_the_default_blue_when_the_track_names_no_cover() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(1));

    assert_drawn_in(&harness, &[KNOB], TOKYO_NIGHT_BLUE);
}

#[test]
fn the_accent_is_the_default_blue_while_the_cover_cannot_be_had() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(1));

    assert_drawn_in(&harness, &[KNOB], TOKYO_NIGHT_BLUE);
}

#[test]
fn the_accent_changes_with_the_track() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    serve_cover(&harness, AERODYNAMIC_PICTURE, BLUE);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));
    assert_drawn_in(&harness, &[KNOB], accent_of_cover(RED));

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64));
    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    harness.press(KeyCode::Char('/'));

    assert_ne!(accent_of_cover(BLUE), accent_of_cover(RED));
    assert!(!leans_red(selection_tint(&harness)), "{}", harness.screen());
}
