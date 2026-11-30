//! "Previous": restarts the current Track, or steps back to the one before.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::listens::{accept_listens, listens};
use crate::mix::{
    AERODYNAMIC, AROUND_THE_WORLD, RATE_LIMIT_WINDOW, next_line, serve_media_of,
    serve_track_and_mix, starts_with_samples_of,
};
use crate::playing::{TRACK_ID, play_first_result};
use crate::support::{Harness, SyntheticMedia};

const PREVIOUS: KeyCode = KeyCode::Char('p');
/// Enough for a Track asked for again to be loaded.
const LOAD: Duration = Duration::from_millis(100);

/// The Track started from the search results, with a Mix to follow it.
fn play_track_with_mix(harness: &mut Harness) -> SyntheticMedia {
    let one_more_time = crate::playing::serve_track(harness);
    serve_track_and_mix(harness);
    play_first_result(harness);
    one_more_time
}

fn footer(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn after_three_seconds_previous_restarts_the_current_track() {
    let mut harness = Harness::launch();
    let aerodynamic = serve_track_and_mix(&harness);
    play_first_result(&mut harness);
    harness.press(KeyCode::Char('n'));
    harness.advance(Duration::from_secs(4));
    assert!(harness.screen().contains("0:04"), "{}", harness.screen());

    harness.press(PREVIOUS);

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(screen.contains("0:00"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
}

#[test]
fn within_three_seconds_previous_goes_back_out_of_a_mix_to_the_track_played_before() {
    let mut harness = Harness::launch();
    let one_more_time = play_track_with_mix(&mut harness);
    harness.press(KeyCode::Char('n'));
    harness.advance(Duration::from_secs(2));
    assert!(
        harness.screen().contains("Aerodynamic"),
        "{}",
        harness.screen()
    );

    harness.press(PREVIOUS);
    harness.advance(LOAD);

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(screen.contains("Playing"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &one_more_time
    ));
    assert!(next_line(&harness).contains("Aerodynamic"), "{screen}");
}

#[test]
fn stepping_back_reports_the_track_it_leaves_and_names_the_one_before_as_next() {
    let mut harness = Harness::launch();
    accept_listens(&harness);
    play_track_with_mix(&mut harness);
    harness.press(KeyCode::Char('n'));
    harness.advance(Duration::from_secs(2));

    harness.press(PREVIOUS);
    // The Mix asked for by each Track used up the rate limit.
    harness.advance(RATE_LIMIT_WINDOW);

    let aerodynamic_id = AERODYNAMIC.to_string();
    let left: Vec<_> = listens(&harness)
        .into_iter()
        .filter(|listen| listen["media"]["id"] == aerodynamic_id)
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["lt"], 2);
    assert_eq!(left[0]["next_media"]["media"]["id"], TRACK_ID.to_string());
}

#[test]
fn previous_steps_back_through_several_tracks_and_next_returns_through_them() {
    let mut harness = Harness::launch();
    play_track_with_mix(&mut harness);
    serve_media_of(&harness, AROUND_THE_WORLD);
    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);
    harness.press(KeyCode::Char('n'));
    assert!(
        harness.screen().contains("Around the World"),
        "{}",
        harness.screen()
    );

    harness.press(PREVIOUS);
    harness.advance(LOAD);
    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(next_line(&harness).contains("Around the World"), "{screen}");

    harness.press(PREVIOUS);
    harness.advance(LOAD);
    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(next_line(&harness).contains("Aerodynamic"), "{screen}");

    harness.press(KeyCode::Char('n'));
    harness.advance(LOAD);
    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(next_line(&harness).contains("Around the World"), "{screen}");
}

#[test]
fn previous_goes_back_across_a_track_started_from_the_search_results() {
    let mut harness = Harness::launch();
    play_track_with_mix(&mut harness);
    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);
    let aerodynamic = serve_media_of(&harness, AERODYNAMIC);

    // Starting a Track from the search results replaces the Queue.
    harness.press(KeyCode::Char('/'));
    harness.press(KeyCode::Enter);
    harness.advance(LOAD);
    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(screen.contains("Playing"), "{screen}");

    harness.press(PREVIOUS);
    harness.advance(LOAD);

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(screen.contains("Playing"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
    assert!(next_line(&harness).contains("One More Time"), "{screen}");
}

#[test]
fn with_nothing_before_previous_restarts_the_current_track() {
    let mut harness = Harness::launch();
    let one_more_time = play_track_with_mix(&mut harness);
    harness.advance(Duration::from_secs(2));
    assert!(harness.screen().contains("0:02"), "{}", harness.screen());

    harness.press(PREVIOUS);

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(screen.contains("0:00"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &one_more_time
    ));
    assert!(next_line(&harness).contains("Aerodynamic"), "{screen}");
}

#[test]
fn the_footer_offers_previous_while_playing() {
    let mut harness = Harness::launch();
    play_track_with_mix(&mut harness);

    let footer = footer(&harness);
    assert!(footer.contains("p Previous"), "{footer}");
}
