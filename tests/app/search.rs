use ratatui::crossterm::event::KeyCode;

use crate::support::Harness;

fn type_text(harness: &mut Harness, text: &str) {
    for character in text.chars() {
        harness.press(KeyCode::Char(character));
    }
}

#[test]
fn the_search_popup_is_open_with_focus_in_the_field_at_launch() {
    let mut harness = Harness::launch();
    assert!(harness.screen().contains("Search"), "{}", harness.screen());

    type_text(&mut harness, "daft");

    let screen = harness.screen();
    assert!(screen.contains("daft"), "{screen}");
}

#[test]
fn escape_closes_the_search_popup_and_slash_reopens_it() {
    let mut harness = Harness::launch();

    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(!screen.contains("Search"), "{screen}");
    assert!(screen.contains("Nothing is playing"), "{screen}");

    harness.press(KeyCode::Char('/'));
    type_text(&mut harness, "daft");
    let screen = harness.screen();
    assert!(screen.contains("Search"), "{screen}");
    assert!(screen.contains("daft"), "{screen}");
}
