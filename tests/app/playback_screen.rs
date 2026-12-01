use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::support::Harness;
use crate::visual_language::assert_no_borders;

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
