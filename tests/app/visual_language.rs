//! The visual language shared by every screen: the terminal's own
//! background, borderless panels tinted from the accent, a dimmed screen
//! behind popups and key badges in the footer.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::Color;

use crate::cover::{AERODYNAMIC_PICTURE, BLUE, PICTURE, RED, serve_cover, serve_search_with_cover};
use crate::mix::serve_track_and_mix;
use crate::playing::{PAUSE, SEARCH_TITLE, TRACK_SECONDS, play_first_result};
use crate::support::{Harness, Launch};

/// What the old frames were drawn with.
const BORDER_GLYPHS: [&str; 5] = ["╭", "╮", "╰", "╯", "│"];
const QUEUE_TITLE: &str = "\u{f03a} Queue";
const SIGN_IN_TITLE: &str = "Sign in to Deezer";
/// What marks the selected result.
const SELECTION: &str = "▌";

/// Where `text` first appears on screen, as (column, row).
pub(crate) fn position_of(harness: &Harness, text: &str) -> (u16, u16) {
    harness
        .screen()
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            line.find(text).map(|byte| {
                let column = line[..byte].chars().count();
                (column as u16, row as u16)
            })
        })
        .unwrap_or_else(|| panic!("{text:?} is not on screen:\n{}", harness.screen()))
}

fn cells(harness: &Harness) -> impl Iterator<Item = (u16, u16)> {
    let (width, height) = harness.size();
    (0..height).flat_map(move |y| (0..width).map(move |x| (x, y)))
}

pub(crate) fn assert_no_borders(harness: &Harness) {
    let borders: Vec<_> = cells(harness)
        .filter(|&(x, y)| BORDER_GLYPHS.contains(&harness.cell(x, y).symbol()))
        .collect();
    assert!(
        borders.is_empty(),
        "borders at {borders:?}\n{}",
        harness.screen()
    );
}

/// WCAG relative luminance, enough to tell which of two colours is darker.
pub(crate) fn luminance(color: Color) -> f32 {
    let Color::Rgb(red, green, blue) = color else {
        panic!("{color:?} is not a true colour");
    };
    let [r, g, b] = [red, green, blue].map(|channel| {
        let channel = f32::from(channel) / 255.0;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Asserts that every key in the footer sits on a tinted badge, followed at
/// once by its action in muted text on the terminal's background.
pub(crate) fn assert_footer_keys_are_badges(harness: &Harness) {
    let (width, height) = harness.size();
    let row = height - 1;
    let footer: Vec<_> = (0..width).map(|x| harness.cell(x, row)).collect();
    let screen = harness.screen();
    let mut badges = 0;
    let mut action_colours = Vec::new();
    let mut x = 0;
    while x < footer.len() {
        if footer[x].bg == Color::Reset {
            x += 1;
            continue;
        }
        let badge = footer[x].bg;
        let start = x;
        while x < footer.len() && footer[x].bg == badge {
            x += 1;
        }
        let key: String = footer[start..x].iter().map(|cell| cell.symbol()).collect();
        assert!(!key.trim().is_empty(), "an empty badge\n{screen}");
        let action = footer
            .get(x)
            .unwrap_or_else(|| panic!("{key:?} has no action\n{screen}"));
        assert_eq!(action.bg, Color::Reset, "{key:?}\n{screen}");
        assert_ne!(
            action.symbol(),
            " ",
            "{key:?} is not followed by its action\n{screen}"
        );
        assert_ne!(action.fg, footer[start + 1].fg, "{key:?}\n{screen}");
        action_colours.push(action.fg);
        badges += 1;
    }
    assert!(badges >= 2, "{badges} badges\n{screen}");
    assert!(
        action_colours.windows(2).all(|pair| pair[0] == pair[1]),
        "actions drawn in {action_colours:?}\n{screen}"
    );
}

/// The tints in use while the search popup is open over the playback
/// screen: (panel, selection, badge, overlay).
fn tints(harness: &Harness) -> [Color; 4] {
    let (title_x, title_y) = position_of(harness, SEARCH_TITLE);
    let (selection_x, selection_y) = position_of(harness, SELECTION);
    let (_, height) = harness.size();
    let badge = cells(harness)
        .filter(|&(_, y)| y == height - 1)
        .map(|(x, y)| harness.cell(x, y).bg)
        .find(|&bg| bg != Color::Reset)
        .unwrap_or_else(|| panic!("no badge\n{}", harness.screen()));
    [
        harness.cell(title_x, title_y).bg,
        harness.cell(selection_x, selection_y).bg,
        badge,
        harness.cell(0, height / 2).bg,
    ]
}

#[test]
fn the_screens_draw_on_the_terminals_own_background_without_borders() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);

    assert_eq!(harness.cell(0, 0).bg, Color::Reset);
    assert_eq!(harness.cell(50, 15).bg, Color::Reset);
    assert_no_borders(&harness);
    let screen = harness.screen();
    assert!(screen.contains("Now Playing"), "{screen}");
    assert!(
        screen.contains('%'),
        "the volume is not on screen\n{screen}"
    );
}

#[test]
fn the_playback_screen_has_no_borders_while_a_track_plays() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);

    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));

    assert_eq!(harness.cell(0, 0).bg, Color::Reset);
    assert_no_borders(&harness);
}

#[test]
fn the_search_popup_is_a_tinted_panel_over_a_dimmed_screen() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);
    let (title_x, title_y) = position_of(&harness, "Now Playing");
    let undimmed = harness.cell(title_x, title_y).fg;

    harness.press(KeyCode::Char('/'));

    assert_no_borders(&harness);
    let (search_x, search_y) = position_of(&harness, SEARCH_TITLE);
    let panel = harness.cell(search_x, search_y).bg;
    let outside = harness.cell(0, 15).bg;
    assert_ne!(panel, Color::Reset);
    assert_ne!(outside, Color::Reset);
    assert_ne!(panel, outside);
    assert!(luminance(outside) < luminance(panel));
    let dimmed = harness.cell(title_x, title_y);
    assert_eq!(dimmed.symbol(), "N", "{}", harness.screen());
    assert!(luminance(dimmed.fg) < luminance(undimmed));
    assert_eq!(dimmed.bg, outside);
}

#[test]
fn the_queue_popup_is_a_tinted_panel_over_a_dimmed_screen() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);

    harness.press(KeyCode::Char('u'));

    assert_no_borders(&harness);
    let (queue_x, queue_y) = position_of(&harness, QUEUE_TITLE);
    let panel = harness.cell(queue_x, queue_y).bg;
    let outside = harness.cell(0, 15).bg;
    assert_ne!(panel, Color::Reset);
    assert_ne!(outside, Color::Reset);
    assert!(luminance(outside) < luminance(panel));
    let (name_x, name_y) = position_of(&harness, "Aerodynamic");
    assert_eq!(harness.cell(name_x, name_y).bg, panel);
}

#[test]
fn the_sign_in_screen_is_a_tinted_panel_without_borders() {
    let harness = Launch::signed_out().start();

    assert_no_borders(&harness);
    let (title_x, title_y) = position_of(&harness, SIGN_IN_TITLE);
    let (help_x, help_y) = position_of(&harness, "Paste your ARL");
    assert_ne!(harness.cell(title_x, title_y).bg, Color::Reset);
    assert_eq!(
        harness.cell(help_x, help_y).bg,
        harness.cell(title_x, title_y).bg
    );
    assert_eq!(harness.cell(0, 0).bg, Color::Reset);
}

#[test]
fn the_tints_follow_the_accent_of_the_cover() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    serve_cover(&harness, AERODYNAMIC_PICTURE, BLUE);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));
    harness.press(KeyCode::Char('/'));
    let red = tints(&harness);
    harness.press(KeyCode::Esc);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64));
    harness.press(KeyCode::Char('/'));
    let blue = tints(&harness);

    let [panel, selection, badge, overlay] = red;
    assert!(red.iter().all(|&tint| tint != Color::Reset), "{red:?}");
    assert_ne!(panel, selection);
    assert_ne!(panel, badge);
    assert_ne!(panel, overlay);
    for (red, blue) in red.into_iter().zip(blue) {
        assert_ne!(red, blue);
    }
}

#[test]
fn the_tints_come_from_the_default_accent_when_nothing_is_playing() {
    let mut harness = Harness::launch();
    serve_search_with_cover(&harness, PICTURE);
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }

    harness.advance(PAUSE);

    let tints = tints(&harness);
    assert!(tints.iter().all(|&tint| tint != Color::Reset), "{tints:?}");
}

#[test]
fn the_footer_draws_its_keys_as_badges_in_every_context() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    assert_footer_keys_are_badges(&harness);
    harness.press(KeyCode::Tab);
    assert_footer_keys_are_badges(&harness);
    harness.press(KeyCode::Tab);
    play_first_result(&mut harness);
    assert_footer_keys_are_badges(&harness);
    harness.press(KeyCode::Char('u'));
    assert_footer_keys_are_badges(&harness);

    let signed_out = Launch::signed_out().start();
    assert_footer_keys_are_badges(&signed_out);
}
