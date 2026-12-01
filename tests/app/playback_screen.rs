use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::Color;

use crate::support::Harness;

const TOKYO_NIGHT_BACKGROUND: Color = Color::Rgb(0x1a, 0x1b, 0x26);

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
fn the_playback_screen_has_a_rounded_border_on_the_tokyo_night_background() {
    let harness = Harness::launch();

    assert_eq!(harness.cell(0, 0).symbol(), "╭");
    assert_eq!(harness.cell(0, 0).bg, TOKYO_NIGHT_BACKGROUND);
    assert_eq!(harness.cell(50, 15).bg, TOKYO_NIGHT_BACKGROUND);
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
    assert_eq!(harness.cell(119, 0).symbol(), "╮");
    assert_eq!(harness.cell(0, 38).symbol(), "╰");
}

#[test]
fn nothing_plays_on_its_own_after_launch() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);

    harness.advance(Duration::from_secs(60));

    assert!(harness.screen().contains("Nothing is playing"));
    assert!(harness.audio().samples().is_empty());
}
