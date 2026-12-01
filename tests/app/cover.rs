//! The Cover of what is playing, on the playback screen. The harness draws
//! it as the half-block mosaic, so each cell carries the Cover's colours.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::Color;

use crate::mix::serve_track_and_mix;
use crate::playing::{TRACK_ID, TRACK_SECONDS, play_first_result, serve_track};
use crate::support::{Harness, Upstream, read_fixture};

/// What the Cover of [`TRACK_ID`] is called on Deezer's image CDN.
pub(crate) const PICTURE: &str = "0123456789abcdef0123456789abcdef";
pub(crate) const RED: [u8; 3] = [200, 30, 60];
pub(crate) const BLUE: [u8; 3] = [20, 60, 210];
/// The Cover named by the recorded Mix for its first Track, Aerodynamic.
pub(crate) const AERODYNAMIC_PICTURE: &str = "5718f7c81c27e0b2417e2a4c45224f8a";
/// What stands in for a Cover there is none of to show.
pub(crate) const PLACEHOLDER: &str = "\u{f0025}";
/// More cells than any text on the playback screen paints, fewer than the
/// Cover covers at the default size.
const DRAWN: usize = 100;

/// Where a Cover is fetched from, as the public API's `cover_big` URLs
/// name it.
pub(crate) fn cover_target(picture: &str) -> String {
    format!("/images/cover/{picture}/500x500-000000-80-0-0.jpg")
}

/// A Cover of a single colour, encoded as Deezer's CDN would serve it.
pub(crate) fn cover_of(color: [u8; 3]) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(32, 32, image::Rgb(color));
    let mut encoded = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut encoded, image::ImageFormat::Png)
        .expect("a PNG is encoded in memory");
    encoded.into_inner()
}

/// The search answer of [`serve_track`], with the first Track's Album
/// naming its Cover `picture`, as recorded answers do.
pub(crate) fn serve_search_with_cover(harness: &Harness, picture: &str) {
    let mut search: serde_json::Value =
        serde_json::from_slice(&read_fixture("public_api/search_track.json"))
            .expect("JSON fixture");
    let track = &mut search["data"][0];
    assert_eq!(track["id"], TRACK_ID);
    track["album"]["md5_image"] = picture.into();
    harness.deezer().serve_body(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=daft+punk",
        search.to_string().into_bytes(),
    );
}

pub(crate) fn serve_cover(harness: &Harness, picture: &str, color: [u8; 3]) {
    harness.deezer().serve_body(
        Upstream::Images,
        "GET",
        &cover_target(picture),
        cover_of(color),
    );
}

/// Cells of the screen painted in `color`.
pub(crate) fn cells_of(harness: &Harness, [red, green, blue]: [u8; 3]) -> usize {
    let color = Color::Rgb(red, green, blue);
    let (width, height) = harness.size();
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| harness.cell(x, y).bg == color)
        .count()
}

#[test]
fn the_cover_of_the_playing_track_is_drawn_on_the_playback_screen() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);

    play_first_result(&mut harness);

    let cells = cells_of(&harness, RED);
    assert!(
        cells > DRAWN,
        "{cells} cells of the Cover\n{}",
        harness.screen()
    );
    assert!(harness.screen().contains("One More Time"));
}

fn shows_placeholder(harness: &Harness) -> bool {
    harness.screen().contains(PLACEHOLDER)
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
fn the_cover_changes_with_the_track() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    serve_cover(&harness, AERODYNAMIC_PICTURE, BLUE);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    assert!(
        harness.screen().contains("Aerodynamic"),
        "{}",
        harness.screen()
    );
    assert_eq!(cells_of(&harness, RED), 0);
    assert!(cells_of(&harness, BLUE) > DRAWN);
}

#[test]
fn a_placeholder_stands_in_while_the_cover_loads() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    harness
        .deezer()
        .hold(Upstream::Images, "GET", &cover_target(PICTURE));
    play_first_result(&mut harness);

    assert!(shows_placeholder(&harness), "{}", harness.screen());
    assert_eq!(cells_of(&harness, RED), 0);

    harness
        .deezer()
        .release(Upstream::Images, "GET", &cover_target(PICTURE));
    harness.advance(Duration::ZERO);

    assert!(!shows_placeholder(&harness), "{}", harness.screen());
    assert!(cells_of(&harness, RED) > DRAWN);
}

#[test]
fn a_placeholder_stands_in_when_the_track_names_no_cover() {
    let mut harness = Harness::launch();
    serve_track(&harness);

    play_first_result(&mut harness);

    assert!(shows_placeholder(&harness), "{}", harness.screen());
    assert!(harness.deezer().requests(Upstream::Images).is_empty());
}

#[test]
fn a_placeholder_stands_in_when_nothing_is_playing() {
    let mut harness = Harness::launch();

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(screen.contains("Nothing is playing"), "{screen}");
    assert!(shows_placeholder(&harness), "{screen}");
}

#[test]
fn a_cover_that_cannot_be_fetched_leaves_the_placeholder_and_the_track_plays() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);

    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));

    assert_eq!(harness.deezer().requests(Upstream::Images).len(), 1);
    assert!(shows_placeholder(&harness), "{}", harness.screen());
    assert!(footer(&harness).contains("Pause"), "{}", harness.screen());
    let heard = harness.audio().samples();
    assert!(!heard.is_empty());
    assert_eq!(heard[..], media.samples[..heard.len()]);
}

#[test]
fn a_cover_that_cannot_be_decoded_leaves_the_placeholder_and_the_track_plays() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);
    harness.deezer().serve_body(
        Upstream::Images,
        "GET",
        &cover_target(PICTURE),
        b"not an image".to_vec(),
    );

    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));

    assert!(shows_placeholder(&harness), "{}", harness.screen());
    assert!(footer(&harness).contains("Pause"), "{}", harness.screen());
    assert!(!harness.audio().samples().is_empty());
}

#[test]
fn popups_are_drawn_over_the_cover_and_it_comes_back_when_they_close() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    play_first_result(&mut harness);
    let whole = cells_of(&harness, RED);

    for (open, title) in [
        (KeyCode::Char('u'), "Queue"),
        (KeyCode::Char('/'), "Search"),
    ] {
        harness.press(open);
        let screen = harness.screen();
        assert!(screen.contains(title), "{screen}");
        let uncovered = cells_of(&harness, RED);
        assert!(
            uncovered < whole,
            "{uncovered} of {whole} cells still show\n{screen}"
        );

        harness.press(KeyCode::Esc);
        assert_eq!(cells_of(&harness, RED), whole, "{}", harness.screen());
    }
}

#[test]
fn covers_are_held_in_memory_only() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_search_with_cover(&harness, PICTURE);
    serve_cover(&harness, PICTURE, RED);
    serve_cover(&harness, AERODYNAMIC_PICTURE, BLUE);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));
    assert!(cells_of(&harness, BLUE) > DRAWN);

    // Besides the ARL, only the times of the searches sent.
    assert_eq!(
        harness.files_on_disk(),
        vec![harness.arl_path(), harness.searches_path()]
    );
}
