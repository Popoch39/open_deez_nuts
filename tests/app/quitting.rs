use ratatui::crossterm::event::{KeyCode, KeyModifiers};

use crate::support::Harness;

#[test]
fn the_quit_key_exits_and_stops_the_music() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);
    assert!(!harness.has_quit());

    harness.press(KeyCode::Char('q'));

    assert!(harness.has_quit());
    assert!(harness.audio().is_stopped());
}

#[test]
fn ctrl_c_exits_like_in_any_terminal_program() {
    let mut harness = Harness::launch();

    harness.press_with(KeyCode::Char('c'), KeyModifiers::CONTROL);

    assert!(harness.has_quit());
}

#[test]
fn other_keys_do_not_exit() {
    let mut harness = Harness::launch();

    harness.press(KeyCode::Char('x'));

    assert!(!harness.has_quit());
}
