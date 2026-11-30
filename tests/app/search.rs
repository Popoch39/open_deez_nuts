use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::support::{Harness, Upstream};

/// Long enough for any search pause to be over.
const PAUSE: Duration = Duration::from_secs(1);

fn launch_with_search_fixtures() -> Harness {
    let harness = Harness::launch();
    let deezer = harness.deezer();
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=daft+punk",
        "public_api/search_track.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=daft",
        "public_api/search_track_daft.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=zzzz",
        "public_api/search_track_empty.json",
    );
    harness
}

fn search_targets(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PublicApi)
        .into_iter()
        .map(|request| request.target)
        .collect()
}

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
fn results_appear_after_a_short_pause_in_typing() {
    let mut harness = launch_with_search_fixtures();

    type_text(&mut harness, "daft punk");
    harness.advance(Duration::from_millis(100));
    assert!(search_targets(&harness).is_empty());
    assert!(!harness.screen().contains("One More Time"));

    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert_eq!(search_targets(&harness), vec!["/search/track?q=daft+punk"]);
}

#[test]
fn typing_during_the_pause_sends_only_the_latest_query() {
    let mut harness = launch_with_search_fixtures();

    type_text(&mut harness, "daft");
    harness.advance(Duration::from_millis(100));
    type_text(&mut harness, " punk");
    harness.advance(PAUSE);

    assert_eq!(search_targets(&harness), vec!["/search/track?q=daft+punk"]);
}

#[test]
fn a_response_to_an_older_query_never_replaces_the_results_of_a_newer_one() {
    let mut harness = launch_with_search_fixtures();
    let deezer = harness.deezer();
    deezer.hold(Upstream::PublicApi, "GET", "/search/track?q=daft");

    type_text(&mut harness, "daft");
    harness.advance(PAUSE);
    type_text(&mut harness, " punk");
    harness.advance(PAUSE);
    assert!(harness.screen().contains("One More Time"));

    harness
        .deezer()
        .release(Upstream::PublicApi, "GET", "/search/track?q=daft");
    harness.advance(PAUSE);

    assert_eq!(
        search_targets(&harness),
        vec!["/search/track?q=daft", "/search/track?q=daft+punk"]
    );
    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(!screen.contains("Around the World"), "{screen}");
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
