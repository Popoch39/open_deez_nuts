//! The Queue popup: a read-only view of the Tracks to come.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::Modifier;

use crate::mix::{
    AROUND_THE_WORLD, DIGITAL_LOVE, MIX_CALL, RATE_LIMIT_WINDOW, serve_media_of, serve_refill,
    serve_track_and_mix,
};
use crate::playing::{TRACK_SECONDS, play_first_result, serve_track};
use crate::support::{Harness, Upstream};
use crate::visual_language::{assert_centred_in_panel, assert_hint_is_a_badge, luminance};

const QUEUE_TITLE: &str = "\u{f03a} Queue";
const QUEUE_KEY: KeyCode = KeyCode::Char('u');

fn footer(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned()
}

/// The names of the Tracks the popup lists, top to bottom.
fn listed(harness: &Harness) -> Vec<String> {
    let screen = harness.screen();
    let Some((title_row, column)) = position_of(&screen, QUEUE_TITLE) else {
        return Vec::new();
    };
    let names = [
        "One More Time",
        "Aerodynamic",
        "Around the World",
        "Digital Love",
        "Something About Us",
    ];
    // The popup ends where its tint does.
    let panel = harness.cell(column as u16, title_row as u16).bg;
    screen
        .lines()
        .enumerate()
        .skip(title_row + 1)
        .take_while(|&(row, _)| harness.cell(column as u16, row as u16).bg == panel)
        .map(|(_, line)| line)
        .filter_map(|line| names.iter().find(|name| line.contains(*name)))
        .map(|name| (*name).to_owned())
        .collect()
}

/// A Mix of `count` Tracks named "Mix Track 1", "Mix Track 2" and so on,
/// longer than the popup can show at once.
fn serve_long_mix(harness: &Harness, count: u64) {
    let tracks: Vec<String> = (1..=count)
        .map(|number| {
            format!(
                r#"{{"SNG_ID":"{}","SNG_TITLE":"Mix Track {number}","ART_NAME":"Daft Punk","ALB_TITLE":"Discovery","DURATION":"200"}}"#,
                900_000 + number
            )
        })
        .collect();
    let mix = format!(
        r#"{{"error":[],"results":{{"data":[{}]}}}}"#,
        tracks.join(",")
    );
    harness
        .deezer()
        .serve_body(Upstream::PrivateApi, "POST", MIX_CALL, mix.into_bytes());
}

/// Where `text` first appears on screen, as (row, column).
fn position_of(screen: &str, text: &str) -> Option<(usize, usize)> {
    screen.lines().enumerate().find_map(|(row, line)| {
        line.find(text)
            .map(|byte| (row, line[..byte].chars().count()))
    })
}

#[test]
fn a_key_opens_a_popup_listing_the_upcoming_tracks_in_order_as_cards() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);

    harness.press(QUEUE_KEY);

    let screen = harness.screen();
    let title = position_of(&screen, QUEUE_TITLE).expect(&screen);
    let first = position_of(&screen, "Aerodynamic").expect(&screen);
    let second = position_of(&screen, "Around the World").expect(&screen);
    assert!(title.0 < first.0 && first.0 < second.0, "{screen}");
    // Two-line cards: the details sit under the name.
    let details = screen.lines().nth(first.0 + 1).unwrap_or_default();
    assert!(details.contains("Daft Punk · Discovery"), "{screen}");
}

#[test]
fn queued_tracks_are_drawn_like_search_results() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);

    harness.press(QUEUE_KEY);

    let screen = harness.screen();
    let (row, column) = position_of(&screen, "Aerodynamic").expect(&screen);
    let (x, y) = (column as u16, row as u16);
    assert_ne!(harness.cell(x - 2, y).symbol().trim(), "", "{screen}");
    // The details sit under the name, past the icon.
    let details_column =
        position_of(&screen, "Daft Punk · Discovery · 3:32").map(|(_, column)| column);
    assert_eq!(details_column, Some(column), "{screen}");
    let name = harness.cell(x, y);
    assert!(!name.modifier.contains(Modifier::BOLD), "{screen}");
    assert!(
        luminance(name.fg) > luminance(harness.cell(x, y + 1).fg),
        "{screen}"
    );
}

#[test]
fn the_playback_footer_offers_the_key_that_opens_the_queue() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);

    play_first_result(&mut harness);

    let footer = footer(&harness);
    assert!(footer.contains("u Queue"), "{footer}");
}

#[test]
fn escape_closes_the_popup() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);
    harness.press(QUEUE_KEY);

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(!screen.contains(QUEUE_TITLE), "{screen}");
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(footer(&harness).contains("u Queue"), "{screen}");
}

#[test]
fn the_footer_lists_the_keys_of_the_popup() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);

    harness.press(QUEUE_KEY);

    let footer = footer(&harness);
    assert!(footer.contains("Esc Close"), "{footer}");
    assert!(!footer.contains("u Queue"), "{footer}");
}

#[test]
fn the_list_follows_the_queue_when_a_track_ends() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);
    harness.press(QUEUE_KEY);
    assert_eq!(listed(&harness), ["Aerodynamic", "Around the World"]);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    assert_eq!(
        listed(&harness),
        ["Around the World"],
        "{}",
        harness.screen()
    );
}

#[test]
fn the_list_follows_the_queue_when_the_listener_skips() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);
    harness.press(QUEUE_KEY);

    harness.press(KeyCode::Char('n'));

    assert_eq!(
        listed(&harness),
        ["Around the World"],
        "{}",
        harness.screen()
    );
}

#[test]
fn the_list_follows_the_queue_when_a_mix_refills_it() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_media_of(&harness, AROUND_THE_WORLD);
    serve_media_of(&harness, DIGITAL_LOVE);
    play_first_result(&mut harness);
    serve_refill(&harness);
    harness.press(QUEUE_KEY);

    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);

    assert_eq!(
        listed(&harness),
        ["Around the World", "Digital Love", "Something About Us"],
        "{}",
        harness.screen()
    );
}

#[test]
fn the_popup_offers_no_way_to_reorder_remove_or_jump_to_a_track() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);
    harness.press(QUEUE_KEY);

    for code in [
        KeyCode::Down,
        KeyCode::Char('j'),
        KeyCode::Enter,
        KeyCode::Delete,
        KeyCode::Backspace,
        KeyCode::Char('d'),
        KeyCode::Char('x'),
        KeyCode::Char('J'),
        KeyCode::Char('K'),
    ] {
        harness.press(code);
    }

    assert_eq!(
        listed(&harness),
        ["Aerodynamic", "Around the World"],
        "{}",
        harness.screen()
    );
    let footer = footer(&harness);
    for action in ["Play", "Move", "Remove", "Delete", "Select"] {
        assert!(!footer.contains(action), "{footer}");
    }
    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
}

#[test]
fn an_empty_queue_says_so() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);

    harness.press(QUEUE_KEY);

    let screen = harness.screen();
    assert!(screen.contains(QUEUE_TITLE), "{screen}");
    assert!(screen.contains("Nothing is queued"), "{screen}");
}

#[test]
fn an_empty_queue_says_so_in_the_middle_of_the_popup_and_tells_how_tracks_get_queued() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);

    harness.press(QUEUE_KEY);

    let screen = harness.screen();
    let (title_row, _) = position_of(&screen, QUEUE_TITLE).expect(&screen);
    let nothing = assert_centred_in_panel(
        &harness,
        QUEUE_TITLE,
        title_row as u16 + 1,
        "Nothing is queued",
    );
    let (how, _) = position_of(
        &screen,
        "Starting an Album or an Artist queues the Tracks after it",
    )
    .expect(&screen);
    assert!(usize::from(nothing) < how, "{screen}");
    assert_hint_is_a_badge(&harness, "Esc", "Close");
}

#[test]
fn at_the_smallest_size_an_empty_queue_wraps_its_explanation_and_gives_up_its_keys() {
    let mut harness = Harness::launch_with_size(60, 16);
    harness.press(KeyCode::Esc);

    harness.press(QUEUE_KEY);

    let screen = harness.screen();
    assert!(screen.contains("Nothing is queued"), "{screen}");
    let explanation: String = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        explanation.contains("When the Queue runs out, a Mix of similar Tracks takes over"),
        "{screen}"
    );
    // Only the footer's.
    assert_eq!(screen.matches("Esc Close").count(), 1, "{screen}");
}

#[test]
fn the_list_scrolls_to_show_tracks_further_ahead() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_long_mix(&harness, 20);
    play_first_result(&mut harness);
    harness.press(QUEUE_KEY);
    let screen = harness.screen();
    assert!(screen.contains("Mix Track 1 "), "{screen}");
    assert!(!screen.contains("Mix Track 20"), "{screen}");

    for _ in 0..20 {
        harness.press(KeyCode::Char('j'));
    }

    let screen = harness.screen();
    assert!(screen.contains("Mix Track 20"), "{screen}");
    assert!(!screen.contains("Mix Track 1 "), "{screen}");

    harness.press(KeyCode::Up);
    harness.press(KeyCode::Char('k'));
    let screen = harness.screen();
    assert!(!screen.contains("Mix Track 20"), "{screen}");
    assert!(screen.contains("Mix Track 18"), "{screen}");
}

#[test]
fn the_footer_offers_to_scroll() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    play_first_result(&mut harness);

    harness.press(QUEUE_KEY);

    let footer = footer(&harness);
    assert!(footer.contains("↑↓/jk Scroll"), "{footer}");
}
