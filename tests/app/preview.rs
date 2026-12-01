//! The preview panel beside the search results and the lists of opened
//! Artists and Albums, with the selected entry's Cover or Picture. The
//! harness draws images as the half-block mosaic, so each cell carries the
//! image's colours.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::cover::{BLUE, PLACEHOLDER, RED, cells_of, cover_of, cover_target};
use crate::support::{Harness, Upstream, read_fixture};

/// What the Cover of the Album "Discovery" is called on Deezer's image CDN.
const DISCOVERY_COVER: &str = "d15c0e77d15c0e77d15c0e77d15c0e77";
/// What the Cover of the Album of the Track "One More Time" is called there.
const ONE_MORE_TIME_COVER: &str = "0a0e0a0e0a0e0a0e0a0e0a0e0a0e0a0e";
/// What the picture of the Artist "Daft Punk" is called there, as recorded.
const DAFT_PUNK_PICTURE: &str = "638e69b9caaf9f9f3f8826febea7b543";
const DISCOVERY_CALL: &str = "/album/302127";
/// Fewer cells than a preview image covers, more than any text paints.
const DRAWN: usize = 20;
/// Wide enough for the preview panel beside the list.
const WIDE: (u16, u16) = (120, 30);
/// Too narrow for it: the list takes the whole width.
const NARROW: (u16, u16) = (80, 30);
const GREEN: [u8; 3] = [30, 200, 60];
/// Long enough for any search pause to be over.
const PAUSE: Duration = Duration::from_secs(1);
/// How long the selection must stay on a result for its image to be asked
/// for.
const SELECTION_REST: Duration = Duration::from_millis(150);

/// Where an Artist's picture is fetched from, as the public API's
/// `picture_big` URLs name it.
fn picture_target(picture: &str) -> String {
    format!("/images/artist/{picture}/500x500-000000-80-0-0.jpg")
}

/// `fixture` with `change` made to each of its listed items.
fn serve_changed(
    harness: &Harness,
    target: &str,
    fixture: &str,
    change: impl Fn(&mut serde_json::Value),
) {
    let mut answer: serde_json::Value =
        serde_json::from_slice(&read_fixture(fixture)).expect("JSON fixture");
    for item in answer["data"]
        .as_array_mut()
        .expect("a list of items")
        .iter_mut()
    {
        change(item);
    }
    harness.deezer().serve_body(
        Upstream::PublicApi,
        "GET",
        target,
        answer.to_string().into_bytes(),
    );
}

/// A search for "daft punk" finds one Track, "One More Time", the Artist
/// "Daft Punk" first, then Albums, "Discovery" second. Every Album names its
/// Cover and every Artist their picture, the Discovery and Daft Punk ones as
/// given.
fn serve_search(harness: &Harness, discovery_cover: &'static str, daft_punk_picture: &'static str) {
    serve_changed(
        harness,
        "/search/track?q=daft+punk",
        "public_api/search_track.json",
        |track| track["album"]["md5_image"] = ONE_MORE_TIME_COVER.into(),
    );
    let album_cover = move |album: &mut serde_json::Value| {
        album["md5_image"] = if album["id"] == 302127 {
            discovery_cover.to_owned()
        } else {
            format!("{:0>32}", album["id"])
        }
        .into();
    };
    serve_changed(
        harness,
        "/search/album?q=daft+punk",
        "public_api/search_album.json",
        album_cover,
    );
    serve_changed(
        harness,
        "/artist/27/albums",
        "public_api/artist_albums.json",
        album_cover,
    );
    serve_changed(
        harness,
        "/search/artist?q=daft+punk",
        "public_api/search_artist.json",
        |artist| {
            let picture = if artist["id"] == 27 {
                daft_punk_picture.to_owned()
            } else {
                format!("{:0>32}", artist["id"])
            };
            artist["picture_big"] = format!(
                "https://cdn-images.dzcdn.net/images/artist/{picture}/500x500-000000-80-0-0.jpg"
            )
            .into();
        },
    );
    let deezer = harness.deezer();
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/artist/27/top?limit=10",
        "public_api/artist_top.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        DISCOVERY_CALL,
        "public_api/album.json",
    );
}

fn serve_image(harness: &Harness, target: &str, color: [u8; 3]) {
    harness
        .deezer()
        .serve_body(Upstream::Images, "GET", target, cover_of(color));
}

fn search_daft_punk(harness: &mut Harness) {
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);
}

/// Searches, then opens "Discovery": below the one Track, the three
/// Artists and the first Album.
fn open_discovery(harness: &mut Harness) {
    search_daft_punk(harness);
    for _ in 0..5 {
        harness.press(KeyCode::Down);
    }
    harness.advance(SELECTION_REST);
    harness.press(KeyCode::Enter);
}

/// Searches, then opens "Daft Punk": the first Artist, below the one Track.
fn open_daft_punk(harness: &mut Harness) {
    search_daft_punk(harness);
    harness.press(KeyCode::Down);
    harness.press(KeyCode::Enter);
}

fn image_targets(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::Images)
        .into_iter()
        .map(|request| request.target)
        .collect()
}

/// Whether the placeholder shows inside the search popup, rather than on
/// the playback screen under it: within the run of cells that carry the
/// popup's tint on its title row.
fn shows_placeholder(harness: &Harness) -> bool {
    let screen = harness.screen();
    let Some((top, title)) = screen.lines().enumerate().find_map(|(row, line)| {
        line.find(" Search ")
            .map(|byte| (row, line[..byte].chars().count()))
    }) else {
        return false;
    };
    let (width, height) = harness.size();
    let (top, title) = (top as u16, title as u16);
    let panel = harness.cell(title, top).bg;
    let in_popup = |x: u16| harness.cell(x, top).bg == panel;
    let left = (0..=title)
        .rev()
        .take_while(|&x| in_popup(x))
        .last()
        .unwrap_or(title);
    let right = (title..width)
        .take_while(|&x| in_popup(x))
        .last()
        .unwrap_or(title);
    (top + 1..height).any(|y| (left..=right).any(|x| harness.cell(x, y).symbol() == PLACEHOLDER))
}

fn launch(size: (u16, u16)) -> Harness {
    Harness::launch_with_size(size.0, size.1)
}

fn occurrences(harness: &Harness, text: &str) -> usize {
    harness.screen().matches(text).count()
}

#[test]
fn a_wide_search_previews_the_selected_result_beside_the_list() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(ONE_MORE_TIME_COVER), GREEN);

    search_daft_punk(&mut harness);

    let screen = harness.screen();
    let cells = cells_of(&harness, GREEN);
    assert!(cells > DRAWN, "{cells} cells of the Cover\n{screen}");
    // Once in the list, once in full under the Cover.
    assert_eq!(occurrences(&harness, "One More Time"), 2, "{screen}");
    assert_eq!(image_targets(&harness), [cover_target(ONE_MORE_TIME_COVER)]);
}

#[test]
fn a_narrow_search_has_no_preview_and_fetches_no_image() {
    let mut harness = launch(NARROW);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(ONE_MORE_TIME_COVER), GREEN);

    search_daft_punk(&mut harness);

    let screen = harness.screen();
    assert_eq!(occurrences(&harness, "One More Time"), 1, "{screen}");
    assert_eq!(cells_of(&harness, GREEN), 0);
    assert!(!shows_placeholder(&harness), "{screen}");
    assert!(image_targets(&harness).is_empty());
}

#[test]
fn moving_the_selection_previews_the_newly_selected_result_only() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(ONE_MORE_TIME_COVER), GREEN);
    serve_image(&harness, &picture_target(DAFT_PUNK_PICTURE), BLUE);
    search_daft_punk(&mut harness);

    harness.press(KeyCode::Down);
    harness.advance(SELECTION_REST);

    let screen = harness.screen();
    assert!(cells_of(&harness, BLUE) > DRAWN, "{screen}");
    assert_eq!(cells_of(&harness, GREEN), 0, "{screen}");
    assert_eq!(occurrences(&harness, "One More Time"), 1, "{screen}");
    assert!(occurrences(&harness, "39 Albums") == 2, "{screen}");
    // Justice, Calvin Harris and the Albums were never selected.
    assert_eq!(
        image_targets(&harness),
        [
            cover_target(ONE_MORE_TIME_COVER),
            picture_target(DAFT_PUNK_PICTURE)
        ]
    );
}

#[test]
fn a_previous_selections_image_arriving_late_is_not_shown() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(ONE_MORE_TIME_COVER), GREEN);
    serve_image(&harness, &picture_target(DAFT_PUNK_PICTURE), BLUE);
    harness
        .deezer()
        .hold(Upstream::Images, "GET", &cover_target(ONE_MORE_TIME_COVER));
    search_daft_punk(&mut harness);
    harness.press(KeyCode::Down);
    harness.advance(SELECTION_REST);

    harness
        .deezer()
        .release(Upstream::Images, "GET", &cover_target(ONE_MORE_TIME_COVER));
    harness.advance(Duration::ZERO);

    let screen = harness.screen();
    assert_eq!(cells_of(&harness, GREEN), 0, "{screen}");
    assert!(cells_of(&harness, BLUE) > DRAWN, "{screen}");
}

#[test]
fn a_placeholder_stands_in_while_the_previewed_cover_loads() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(ONE_MORE_TIME_COVER), GREEN);
    harness
        .deezer()
        .hold(Upstream::Images, "GET", &cover_target(ONE_MORE_TIME_COVER));
    search_daft_punk(&mut harness);

    assert!(shows_placeholder(&harness), "{}", harness.screen());
    assert_eq!(cells_of(&harness, GREEN), 0);

    harness
        .deezer()
        .release(Upstream::Images, "GET", &cover_target(ONE_MORE_TIME_COVER));
    harness.advance(Duration::ZERO);

    assert!(!shows_placeholder(&harness), "{}", harness.screen());
    assert!(cells_of(&harness, GREEN) > DRAWN);
}

#[test]
fn a_previewed_cover_that_cannot_be_fetched_leaves_the_placeholder() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);

    search_daft_punk(&mut harness);

    let screen = harness.screen();
    assert!(shows_placeholder(&harness), "{screen}");
    assert_eq!(occurrences(&harness, "One More Time"), 2, "{screen}");
    assert_eq!(image_targets(&harness), [cover_target(ONE_MORE_TIME_COVER)]);
}

/// The row of the popup's title, and the column of its first cell of
/// content: a list at the top of the popup starts on the row under it.
fn popup_top(harness: &Harness) -> u16 {
    let screen = harness.screen();
    let row = screen
        .lines()
        .position(|line| line.contains(" Search "))
        .expect("the search popup is open");
    row as u16
}

fn row_of(harness: &Harness, text: &str) -> u16 {
    let screen = harness.screen();
    let row = screen
        .lines()
        .position(|line| line.contains(text))
        .unwrap_or_else(|| panic!("{text} is not on screen\n{screen}"));
    row as u16
}

#[test]
fn an_opened_album_shows_its_cover_in_the_preview_and_its_list_from_the_top() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(DISCOVERY_COVER), RED);

    open_discovery(&mut harness);

    let screen = harness.screen();
    assert_eq!(row_of(&harness, "tracks"), popup_top(&harness) + 1);
    assert_eq!(
        row_of(&harness, "1. One More Time"),
        popup_top(&harness) + 2
    );
    let cells = cells_of(&harness, RED);
    assert!(cells > DRAWN, "{cells} cells of the Cover\n{screen}");
    assert!(!shows_placeholder(&harness), "{screen}");
    assert!(screen.contains("Daft Punk · 14 Tracks"), "{screen}");
    // Previewed once, when the selection reached it, and not fetched
    // again when opened.
    let discovery = cover_target(DISCOVERY_COVER);
    let fetched = image_targets(&harness);
    assert_eq!(
        fetched
            .iter()
            .filter(|&target| *target == discovery)
            .count(),
        1,
        "{fetched:?}"
    );
}

#[test]
fn an_opened_artist_shows_their_picture_in_the_preview_and_their_list_from_the_top() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &picture_target(DAFT_PUNK_PICTURE), BLUE);

    open_daft_punk(&mut harness);

    let screen = harness.screen();
    assert_eq!(row_of(&harness, "top tracks"), popup_top(&harness) + 1);
    let cells = cells_of(&harness, BLUE);
    assert!(cells > DRAWN, "{cells} cells of the picture\n{screen}");
    assert!(screen.contains("39 Albums"), "{screen}");
    assert_eq!(
        image_targets(&harness),
        [
            cover_target(ONE_MORE_TIME_COVER),
            picture_target(DAFT_PUNK_PICTURE)
        ]
    );
}

#[test]
fn a_narrow_opened_artist_lists_from_the_top_without_an_image() {
    let mut harness = launch(NARROW);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &picture_target(DAFT_PUNK_PICTURE), BLUE);

    open_daft_punk(&mut harness);

    let screen = harness.screen();
    assert_eq!(row_of(&harness, "top tracks"), popup_top(&harness) + 1);
    assert_eq!(cells_of(&harness, BLUE), 0, "{screen}");
    assert!(!shows_placeholder(&harness), "{screen}");
    assert!(image_targets(&harness).is_empty());
}

#[test]
fn a_narrow_opened_artist_or_album_names_itself_on_the_title_row() {
    let mut harness = launch(NARROW);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);

    open_daft_punk(&mut harness);

    let screen = harness.screen();
    let title_row = screen
        .lines()
        .nth(popup_top(&harness).into())
        .unwrap_or_default();
    assert!(title_row.contains("Daft Punk"), "{screen}");

    harness.press(KeyCode::Esc);
    for _ in 0..4 {
        harness.press(KeyCode::Down);
    }
    harness.press(KeyCode::Enter);

    let screen = harness.screen();
    let title_row = screen
        .lines()
        .nth(popup_top(&harness).into())
        .unwrap_or_default();
    assert!(title_row.contains("Discovery"), "{screen}");
}

#[test]
fn scrolling_quickly_fetches_only_the_image_the_selection_rests_on() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(DISCOVERY_COVER), RED);
    search_daft_punk(&mut harness);

    // Past the Artists and onto Discovery, without a pause.
    for _ in 0..5 {
        harness.press(KeyCode::Down);
    }

    assert_eq!(image_targets(&harness), [cover_target(ONE_MORE_TIME_COVER)]);
    assert!(shows_placeholder(&harness), "{}", harness.screen());

    harness.advance(SELECTION_REST);

    assert_eq!(
        image_targets(&harness),
        [
            cover_target(ONE_MORE_TIME_COVER),
            cover_target(DISCOVERY_COVER)
        ]
    );
    assert!(cells_of(&harness, RED) > DRAWN, "{}", harness.screen());
}

#[test]
fn an_album_opened_from_its_artist_shows_its_cover_and_back_shows_the_picture_again() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &picture_target(DAFT_PUNK_PICTURE), BLUE);
    serve_image(&harness, &cover_target(DISCOVERY_COVER), RED);
    open_daft_punk(&mut harness);
    // Discovery is the second Album, below the three Top Tracks.
    for _ in 0..4 {
        harness.press(KeyCode::Down);
    }

    harness.press(KeyCode::Enter);

    assert!(cells_of(&harness, RED) > DRAWN, "{}", harness.screen());
    assert_eq!(cells_of(&harness, BLUE), 0);

    harness.press(KeyCode::Esc);

    assert!(cells_of(&harness, BLUE) > DRAWN, "{}", harness.screen());
    assert_eq!(cells_of(&harness, RED), 0);
    assert_eq!(
        image_targets(&harness),
        [
            cover_target(ONE_MORE_TIME_COVER),
            picture_target(DAFT_PUNK_PICTURE),
            cover_target(DISCOVERY_COVER)
        ]
    );
}

#[test]
fn a_placeholder_stands_in_while_the_cover_loads() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(DISCOVERY_COVER), RED);
    harness
        .deezer()
        .hold(Upstream::Images, "GET", &cover_target(DISCOVERY_COVER));
    open_discovery(&mut harness);

    assert!(shows_placeholder(&harness), "{}", harness.screen());
    assert_eq!(cells_of(&harness, RED), 0);

    harness
        .deezer()
        .release(Upstream::Images, "GET", &cover_target(DISCOVERY_COVER));
    harness.advance(Duration::ZERO);

    assert!(!shows_placeholder(&harness), "{}", harness.screen());
    assert!(cells_of(&harness, RED) > DRAWN);
}

#[test]
fn a_placeholder_stands_in_when_the_album_names_no_cover() {
    let mut harness = launch(WIDE);
    serve_search(&harness, "", DAFT_PUNK_PICTURE);

    open_discovery(&mut harness);

    assert!(shows_placeholder(&harness), "{}", harness.screen());
    let fetched = image_targets(&harness);
    assert!(
        !fetched.iter().any(|target| target.contains("/cover//")),
        "{fetched:?}"
    );
}

#[test]
fn a_placeholder_stands_in_when_the_artist_has_no_picture() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, "");

    open_daft_punk(&mut harness);

    assert!(shows_placeholder(&harness), "{}", harness.screen());
    assert_eq!(image_targets(&harness), [cover_target(ONE_MORE_TIME_COVER)]);
}

#[test]
fn a_cover_that_cannot_be_fetched_leaves_the_placeholder() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);

    open_discovery(&mut harness);

    let screen = harness.screen();
    assert!(shows_placeholder(&harness), "{screen}");
    assert!(screen.contains("1. One More Time"), "{screen}");
}

#[test]
fn preview_images_are_held_in_memory_only() {
    let mut harness = launch(WIDE);
    serve_search(&harness, DISCOVERY_COVER, DAFT_PUNK_PICTURE);
    serve_image(&harness, &cover_target(DISCOVERY_COVER), RED);
    serve_image(&harness, &picture_target(DAFT_PUNK_PICTURE), BLUE);
    open_daft_punk(&mut harness);
    assert!(cells_of(&harness, BLUE) > DRAWN);
    for _ in 0..4 {
        harness.press(KeyCode::Down);
    }
    harness.press(KeyCode::Enter);
    assert!(cells_of(&harness, RED) > DRAWN);

    // Besides the ARL, only the times of the searches sent.
    assert_eq!(
        harness.files_on_disk(),
        vec![harness.arl_path(), harness.searches_path()]
    );
}
