use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::{Color, Modifier};

use crate::support::{Harness, Upstream};
use crate::visual_language::{assert_centred_in_panel, assert_hint_is_a_badge, luminance};

pub(crate) const TOKYO_NIGHT_COMMENT: Color = Color::Rgb(0x56, 0x5f, 0x89);

/// The title of the search popup's border.
const POPUP_TITLE: &str = "\u{f002} Search";

/// The glyph of a search, above the invitation to search.
const ICON: &str = "\u{f002}";

/// Braille frames of the spinner beside a heading still loading.
const SPINNER: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";

/// Columns from the list's first one that placeholder cards may cover.
pub(crate) const PLACEHOLDER_SPAN: u16 = 40;

/// What marked the selected card before the selection became a tint.
const OLD_SELECTION_MARKER: &str = "▌";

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

/// The row and column where `text` first appears on screen.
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

/// The first column of the search popup's list, and the row of its title.
fn list_origin(harness: &Harness) -> (u16, u16) {
    position_of(harness, POPUP_TITLE)
}

/// The rows of the search popup's list whose first cell carries another
/// tint than the popup's own: those of the selected card.
pub(crate) fn selected_rows(harness: &Harness) -> Vec<u16> {
    let (left, title_row) = list_origin(harness);
    let panel = harness.cell(left, title_row).bg;
    let (_, height) = harness.size();
    // The popup ends where the column before its list loses the panel tint.
    (title_row + 1..height)
        .take_while(|&row| harness.cell(left - 1, row).bg == panel)
        .filter(|&row| harness.cell(left, row).bg != panel)
        .collect()
}

/// The tint behind the selected card.
pub(crate) fn selection_tint(harness: &Harness) -> Color {
    let rows = selected_rows(harness);
    let row = rows
        .first()
        .unwrap_or_else(|| panic!("no card is selected:\n{}", harness.screen()));
    harness.cell(list_origin(harness).0, *row).bg
}

/// The name on the selected card.
pub(crate) fn selected_track(harness: &Harness) -> String {
    let (left, _) = list_origin(harness);
    let tint = selection_tint(harness);
    let row = selected_rows(harness)[0];
    let (width, _) = harness.size();
    let card: String = (left..width)
        .map(|x| harness.cell(x, row))
        .take_while(|cell| cell.bg == tint)
        .map(|cell| cell.symbol())
        .collect();
    // The name follows the icon.
    let (_, name) = card.trim().split_once(' ').unwrap_or_default();
    name.trim().to_owned()
}

/// The Track searches sent; each one goes with an Artist search and an
/// Album search for the same query.
fn search_targets(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PublicApi)
        .into_iter()
        .map(|request| request.target)
        .filter(|target| target.starts_with("/search/track"))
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
    assert!(
        harness.screen().contains(POPUP_TITLE),
        "{}",
        harness.screen()
    );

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
fn each_track_is_a_card_with_its_name_in_bold_then_its_details_dimmed() {
    let mut harness = launch_with_search_fixtures();

    type_text(&mut harness, "daft");
    harness.advance(PAUSE);

    let (name_x, name_y) = position_of(&harness, "Around the World");
    assert!(
        harness
            .cell(name_x, name_y)
            .modifier
            .contains(Modifier::BOLD)
    );
    let (details_x, details_y) = position_of(&harness, "Daft Punk · Homework · 7:09");
    assert_eq!(details_y, name_y + 1);
    assert_eq!(harness.cell(details_x, details_y).fg, TOKYO_NIGHT_COMMENT);
    position_of(&harness, "Random Access Memories · 6:09");
}

#[test]
fn the_selected_card_is_tinted_across_the_list_its_name_bright_and_bold() {
    let mut harness = launch_with_search_fixtures();

    type_text(&mut harness, "daft");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(!screen.contains(OLD_SELECTION_MARKER), "{screen}");
    let (left, title_row) = list_origin(&harness);
    let panel = harness.cell(left, title_row).bg;
    let tint = selection_tint(&harness);
    assert_ne!(tint, panel);
    let (name_x, name_y) = position_of(&harness, "Around the World");
    assert_eq!(selected_rows(&harness), [name_y, name_y + 1], "{screen}");
    // The list spans the popup but its margin column on either side.
    let right = (left..harness.size().0)
        .take_while(|&x| harness.cell(x, title_row).bg == panel)
        .last()
        .expect("the popup's width")
        - 1;
    for row in [name_y, name_y + 1] {
        for x in left..=right {
            assert_eq!(harness.cell(x, row).bg, tint, "({x}, {row})\n{screen}");
        }
        assert_eq!(harness.cell(right + 1, row).bg, panel, "{screen}");
    }

    let selected = harness.cell(name_x, name_y);
    let (other_x, other_y) = position_of(&harness, "Get Lucky");
    let other = harness.cell(other_x, other_y);
    let details = harness.cell(other_x, other_y + 1);
    assert!(selected.modifier.contains(Modifier::BOLD));
    assert!(!other.modifier.contains(Modifier::BOLD));
    assert_ne!(other.bg, tint);
    assert!(luminance(selected.fg) > luminance(other.fg), "{screen}");
    assert!(luminance(other.fg) > luminance(details.fg), "{screen}");
}

/// One Track whose title and Album are longer than any card is wide,
/// then a short one.
fn serve_long_names(harness: &Harness) {
    let track = |id: u64, title: &str, album: &str| {
        format!(
            r#"{{"id":{id},"readable":true,"title":"{title}","duration":200,"artist":{{"id":27,"name":"Daft Punk"}},"album":{{"id":1,"title":"{album}","cover_medium":""}},"type":"track"}}"#
        )
    };
    let long = "Long Name ".repeat(12);
    let body = format!(
        r#"{{"data":[{},{}],"total":2}}"#,
        track(
            1,
            &format!("{long}End Of Name"),
            &format!("{long}End Of Album")
        ),
        track(2, "Get Lucky", "Random Access Memories"),
    );
    harness.deezer().serve_body(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=long",
        body.into_bytes(),
    );
}

#[test]
fn names_and_details_too_long_for_the_list_are_cut_with_an_ellipsis() {
    let mut harness = Harness::launch();
    serve_long_names(&harness);

    type_text(&mut harness, "long");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(!screen.contains("End Of"), "{screen}");
    let (x, y) = position_of(&harness, "Long Name");
    let (left, title_row) = list_origin(&harness);
    let panel = harness.cell(left, title_row).bg;
    let tint = selection_tint(&harness);
    let card: Vec<String> = [y, y + 1]
        .iter()
        .map(|&row| {
            (x..harness.size().0)
                .map(|column| harness.cell(column, row))
                .take_while(|cell| cell.bg == tint)
                .map(|cell| cell.symbol())
                .collect::<String>()
        })
        .collect();
    assert!(card[0].trim_end().ends_with('…'), "{screen}");
    assert!(card[1].starts_with("Daft Punk · Long Name"), "{screen}");
    assert!(card[1].trim_end().ends_with('…'), "{screen}");
    assert_ne!(tint, panel);
    // The next card starts right after: this one kept its two lines.
    let next = screen.lines().nth(usize::from(y) + 2).unwrap_or_default();
    assert!(next.contains("Get Lucky"), "{screen}");
}

#[test]
fn section_headings_are_lowercase() {
    let mut harness = launch_with_every_kind_of_result();

    type_text(&mut harness, "daft punk");
    harness.advance(PAUSE);

    let screen = harness.screen();
    let headings: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|line| {
            ["tracks", "artists", "albums"]
                .iter()
                .any(|h| line.ends_with(h))
        })
        .collect();
    assert_eq!(headings.len(), 3, "{screen}");
    for heading in ["Tracks", "Artists", "Albums"] {
        assert!(
            !screen.lines().any(|line| line.trim() == heading),
            "{screen}"
        );
    }
}

/// The rows of the list as text, read from its first column, with the row
/// each starts at.
fn list_rows(harness: &Harness) -> Vec<(u16, String)> {
    let (left, title_row) = list_origin(harness);
    let (width, height) = harness.size();
    (title_row + 1..height)
        .map(|row| {
            let text = (left..width)
                .map(|x| harness.cell(x, row).symbol())
                .collect();
            (row, text)
        })
        .collect()
}

/// The row of the list heading `name`.
pub(crate) fn heading_row(harness: &Harness, name: &str) -> u16 {
    list_rows(harness)
        .into_iter()
        .find(|(_, text)| {
            text.trim_start()
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        .map(|(row, _)| row)
        .unwrap_or_else(|| panic!("no {name:?} heading:\n{}", harness.screen()))
}

/// The glyph beside heading `name` and its colour, if it is a frame of the
/// loading spinner.
pub(crate) fn spinner_beside(harness: &Harness, name: &str) -> Option<(String, Color)> {
    let (left, _) = list_origin(harness);
    let row = heading_row(harness, name);
    let (_, text) = list_rows(harness)
        .into_iter()
        .find(|(at, _)| *at == row)
        .expect("the heading's row");
    let indent = text.chars().take_while(|&c| c == ' ').count();
    let x = left + (indent + name.chars().count() + 1) as u16;
    let cell = harness.cell(x, row);
    SPINNER
        .contains(cell.symbol())
        .then(|| (cell.symbol().to_owned(), cell.fg))
}

/// The rows of the placeholder cards under heading `name`: rows with no
/// text but a tint other than the panel's.
pub(crate) fn placeholder_rows(harness: &Harness, name: &str) -> Vec<u16> {
    let (left, title_row) = list_origin(harness);
    let panel = harness.cell(left, title_row).bg;
    let heading = heading_row(harness, name);
    list_rows(harness)
        .into_iter()
        .skip_while(|(row, _)| *row <= heading)
        .take_while(|(row, text)| {
            text.trim().is_empty()
                && (left..left + PLACEHOLDER_SPAN).any(|x| harness.cell(x, *row).bg != panel)
        })
        .map(|(row, _)| row)
        .collect()
}

pub(crate) fn placeholder_cards(harness: &Harness, name: &str) -> usize {
    let rows = placeholder_rows(harness, name);
    assert_eq!(rows.len() % 2, 0, "{rows:?}\n{}", harness.screen());
    rows.len() / 2
}

/// The shimmer's tint, the brightest of the placeholders under
/// `headings`, and the columns it is at.
pub(crate) fn shimmer(harness: &Harness, headings: &[&str]) -> (Color, Vec<u16>) {
    let (left, title_row) = list_origin(harness);
    let panel = harness.cell(left, title_row).bg;
    let cells: Vec<_> = headings
        .iter()
        .flat_map(|name| placeholder_rows(harness, name))
        .flat_map(|row| (left..left + PLACEHOLDER_SPAN).map(move |x| (x, row)))
        .filter(|&(x, y)| harness.cell(x, y).bg != panel)
        .collect();
    let tint = cells
        .iter()
        .map(|&(x, y)| harness.cell(x, y).bg)
        .max_by(|a, b| luminance(*a).total_cmp(&luminance(*b)))
        .unwrap_or_else(|| panic!("no placeholder is drawn:\n{}", harness.screen()));
    let mut columns: Vec<u16> = cells
        .into_iter()
        .filter(|&(x, y)| harness.cell(x, y).bg == tint)
        .map(|(x, _)| x)
        .collect();
    columns.sort_unstable();
    columns.dedup();
    (tint, columns)
}

/// Whether any cell of the popup is painted with `tint`.
pub(crate) fn popup_shows(harness: &Harness, tint: Color) -> bool {
    let (width, height) = harness.size();
    (0..height).any(|y| (0..width).any(|x| harness.cell(x, y).bg == tint))
}

/// A search for "daft punk" whose Artists and Albums are held back.
fn search_with_artists_and_albums_held(harness: &mut Harness) {
    let deezer = harness.deezer();
    deezer.hold(Upstream::PublicApi, "GET", "/search/artist?q=daft+punk");
    deezer.hold(Upstream::PublicApi, "GET", "/search/album?q=daft+punk");
    type_text(harness, "daft punk");
    harness.advance(PAUSE);
}

#[test]
fn the_three_headings_show_while_a_search_is_pending_and_keep_their_rows_once_the_tracks_arrive() {
    let mut harness = launch_with_every_kind_of_result();
    harness
        .deezer()
        .hold(Upstream::PublicApi, "GET", "/search/track?q=daft+punk");

    search_with_artists_and_albums_held(&mut harness);
    let pending = ["tracks", "artists", "albums"].map(|name| heading_row(&harness, name));
    // At this height one Track fits above the other two sections: as many
    // as this search finds.
    assert_eq!(
        placeholder_cards(&harness, "tracks"),
        1,
        "{}",
        harness.screen()
    );

    harness
        .deezer()
        .release(Upstream::PublicApi, "GET", "/search/track?q=daft+punk");
    harness.advance(Duration::from_millis(10));

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    let arrived = ["tracks", "artists", "albums"].map(|name| heading_row(&harness, name));
    assert_eq!(arrived, pending, "{screen}");
}

#[test]
fn the_tracks_placeholders_fill_the_height_and_artists_and_albums_show_three_each() {
    let mut harness = Harness::launch_with_size(100, 50);
    harness
        .deezer()
        .hold(Upstream::PublicApi, "GET", "/search/track?q=daft");

    type_text(&mut harness, "daft");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert_eq!(placeholder_cards(&harness, "artists"), 3, "{screen}");
    assert_eq!(placeholder_cards(&harness, "albums"), 3, "{screen}");
    assert!(placeholder_cards(&harness, "tracks") > 3, "{screen}");
    // The list ends where the panel's bottom margin starts: one row above
    // the last row painted with the panel tint.
    let (left, title_row) = list_origin(&harness);
    let panel = harness.cell(left, title_row).bg;
    let last_list_row = (title_row..harness.size().1)
        .take_while(|&row| harness.cell(left - 1, row).bg == panel)
        .last()
        .expect("the popup's rows")
        - 1;
    let last_placeholder = *placeholder_rows(&harness, "albums")
        .last()
        .expect("albums placeholders");
    assert!(
        last_list_row - last_placeholder < 2,
        "room for another card is left:\n{screen}"
    );
}

#[test]
fn when_the_tracks_arrive_only_their_placeholders_are_replaced() {
    let mut harness = launch_with_every_kind_of_result();

    search_with_artists_and_albums_held(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert_eq!(
        placeholder_rows(&harness, "tracks"),
        Vec::<u16>::new(),
        "{screen}"
    );
    assert_eq!(placeholder_cards(&harness, "artists"), 3, "{screen}");
    assert_eq!(placeholder_cards(&harness, "albums"), 3, "{screen}");
}

#[test]
fn a_spinner_turns_beside_each_loading_heading() {
    let mut harness = launch_with_every_kind_of_result();
    harness
        .deezer()
        .hold(Upstream::PublicApi, "GET", "/search/track?q=daft+punk");
    search_with_artists_and_albums_held(&mut harness);
    let (left, title_row) = list_origin(&harness);
    let accent = harness.cell(left, title_row).fg;

    let before = ["tracks", "artists", "albums"].map(|name| spinner_beside(&harness, name));
    harness.advance(Duration::from_millis(100));
    let after = ["tracks", "artists", "albums"].map(|name| spinner_beside(&harness, name));

    let screen = harness.screen();
    for (before, after) in before.into_iter().zip(after) {
        let (before, color) = before.unwrap_or_else(|| panic!("no spinner:\n{screen}"));
        let (after, _) = after.unwrap_or_else(|| panic!("no spinner:\n{screen}"));
        assert_ne!(before, after, "{screen}");
        assert_eq!(color, accent, "{screen}");
    }
}

#[test]
fn a_spinner_is_gone_once_its_section_has_loaded() {
    let mut harness = launch_with_every_kind_of_result();

    search_with_artists_and_albums_held(&mut harness);

    let screen = harness.screen();
    assert_eq!(spinner_beside(&harness, "tracks"), None, "{screen}");
    assert!(spinner_beside(&harness, "artists").is_some(), "{screen}");
}

#[test]
fn a_spinner_is_gone_once_its_section_is_empty_or_failed() {
    // No Artists or Albums are served for "zzzz": they fail.
    let mut harness = launch_with_search_fixtures();

    type_text(&mut harness, "zzzz");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(screen.contains("No Tracks match"), "{screen}");
    assert!(screen.contains("Artists could not be found"), "{screen}");
    for name in ["tracks", "artists", "albums"] {
        assert_eq!(spinner_beside(&harness, name), None, "{screen}");
    }
}

#[test]
fn a_shimmer_sweeps_across_the_placeholders_until_nothing_loads() {
    let mut harness = launch_with_every_kind_of_result();
    let deezer = harness.deezer();
    deezer.hold(Upstream::PublicApi, "GET", "/search/track?q=daft+punk");
    search_with_artists_and_albums_held(&mut harness);
    let sections = ["tracks", "artists", "albums"];

    let (tint, before) = shimmer(&harness, &sections);
    harness.advance(Duration::from_millis(250));
    let (_, after) = shimmer(&harness, &sections);
    assert_ne!(before, after, "{}", harness.screen());

    let deezer = harness.deezer();
    for target in [
        "/search/track?q=daft+punk",
        "/search/artist?q=daft+punk",
        "/search/album?q=daft+punk",
    ] {
        deezer.release(Upstream::PublicApi, "GET", target);
    }
    harness.advance(Duration::from_millis(10));
    let screen = harness.screen();
    assert!(screen.contains("Random Access Memories"), "{screen}");
    assert!(!popup_shows(&harness, tint), "{screen}");
}

/// Serves the Artists and Albums matching "daft punk" besides its Tracks.
fn launch_with_every_kind_of_result() -> Harness {
    let harness = launch_with_search_fixtures();
    let deezer = harness.deezer();
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/artist?q=daft+punk",
        "public_api/search_artist.json",
    );
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/album?q=daft+punk",
        "public_api/search_album.json",
    );
    harness
}

/// The glyph in the icon slot of the card named `name`: two columns before
/// the name.
fn icon_of(harness: &Harness, name: &str) -> String {
    let (x, y) = position_of(harness, name);
    harness.cell(x - 2, y).symbol().to_owned()
}

#[test]
fn each_result_card_starts_with_an_icon_for_its_kind() {
    let mut harness = launch_with_every_kind_of_result();

    type_text(&mut harness, "daft punk");
    harness.advance(PAUSE);

    let screen = harness.screen();
    let track = icon_of(&harness, "One More Time");
    let artist = icon_of(&harness, "Justice");
    let album = icon_of(&harness, "Random Access Memories");
    for icon in [&track, &artist, &album] {
        assert_ne!(icon.trim(), "", "{screen}");
    }
    assert_ne!(track, artist, "{screen}");
    assert_ne!(track, album, "{screen}");
    assert_ne!(artist, album, "{screen}");
}

#[test]
fn a_search_that_matches_nothing_says_so() {
    let mut harness = launch_with_search_fixtures();

    type_text(&mut harness, "zzzz");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert!(screen.contains("No Tracks match “zzzz”"), "{screen}");
    // Under its heading, where the names of cards start.
    let (heading_x, heading_y) = position_of(&harness, "tracks");
    let (message_x, message_y) = position_of(&harness, "No Tracks match");
    assert_eq!(
        (message_x, message_y),
        (heading_x + 2, heading_y + 1),
        "{screen}"
    );
}

#[test]
fn before_anything_is_typed_the_results_invite_a_search_in_their_middle() {
    let harness = Harness::launch();

    let (title_x, title_row) = list_origin(&harness);
    // Under the field and the row that sets it apart from the results.
    let body_top = title_row + 3;
    let title = assert_centred_in_panel(&harness, POPUP_TITLE, body_top, "Search Deezer");
    let screen = harness.screen();
    let (_, explanation) = position_of(&harness, "Find Tracks, Artists and Albums by name");
    assert!(title < explanation, "{screen}");
    let accent = harness.cell(title_x, title_row).fg;
    let (width, _) = harness.size();
    let icon = (body_top..title)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .find(|&(x, y)| harness.cell(x, y).symbol() == ICON)
        .unwrap_or_else(|| panic!("no icon above the title\n{screen}"));
    assert_eq!(harness.cell(icon.0, icon.1).fg, accent, "{screen}");
    assert_hint_is_a_badge(&harness, "Enter", "Play/Open");
    assert_hint_is_a_badge(&harness, "Esc", "Close");
}

#[test]
fn a_search_matching_nothing_of_any_kind_says_so_once_in_the_middle() {
    let mut harness = launch_with_search_fixtures();
    for kind in ["artist", "album"] {
        harness.deezer().serve_body(
            Upstream::PublicApi,
            "GET",
            &format!("/search/{kind}?q=zzzz"),
            br#"{"data":[],"total":0}"#.to_vec(),
        );
    }

    type_text(&mut harness, "zzzz");
    harness.advance(PAUSE);

    let screen = harness.screen();
    assert_eq!(screen.matches("No match for “zzzz”").count(), 1, "{screen}");
    assert!(
        screen.contains("Check the spelling or try fewer words"),
        "{screen}"
    );
    for section in ["tracks", "artists", "albums"] {
        assert!(!screen.contains(section), "{screen}");
    }
    let (_, title_row) = list_origin(&harness);
    assert_centred_in_panel(&harness, POPUP_TITLE, title_row + 3, "No match for “zzzz”");
}

#[test]
fn while_the_field_has_focus_every_printable_key_is_text() {
    let mut harness = Harness::launch();

    type_text(&mut harness, "jkq/ ");

    let screen = harness.screen();
    assert!(screen.contains("jkq/"), "{screen}");
    assert!(!harness.has_quit());
}

#[test]
fn while_the_field_has_focus_the_arrow_keys_move_through_the_results() {
    let mut harness = launch_with_search_fixtures();
    type_text(&mut harness, "daft");
    harness.advance(PAUSE);
    assert_eq!(selected_track(&harness), "Around the World");

    harness.press(KeyCode::Down);
    harness.press(KeyCode::Down);
    assert_eq!(selected_track(&harness), "Get Lucky");
    harness.press(KeyCode::Down);
    assert_eq!(selected_track(&harness), "Get Lucky");

    harness.press(KeyCode::Up);
    assert_eq!(selected_track(&harness), "Harder, Better, Faster, Stronger");
    assert!(harness.screen().contains("daft"));
}

#[test]
fn outside_the_field_arrow_keys_and_vim_keys_both_navigate() {
    let mut harness = launch_with_search_fixtures();
    type_text(&mut harness, "daft");
    harness.advance(PAUSE);

    harness.press(KeyCode::Tab);
    harness.press(KeyCode::Char('j'));
    assert_eq!(selected_track(&harness), "Harder, Better, Faster, Stronger");
    harness.press(KeyCode::Down);
    assert_eq!(selected_track(&harness), "Get Lucky");
    harness.press(KeyCode::Char('k'));
    assert_eq!(selected_track(&harness), "Harder, Better, Faster, Stronger");
    harness.press(KeyCode::Up);
    assert_eq!(selected_track(&harness), "Around the World");
    assert!(!harness.screen().contains("daftjk"));

    harness.press(KeyCode::Tab);
    type_text(&mut harness, " punk");
    assert!(harness.screen().contains("daft punk"));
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
fn the_footer_lists_the_keys_for_the_current_context() {
    let mut harness = Harness::launch();
    let in_the_field = footer(&harness);
    assert!(in_the_field.contains("↑↓ Select"), "{in_the_field}");
    assert!(in_the_field.contains("Tab Results"), "{in_the_field}");
    assert!(in_the_field.contains("Esc Close"), "{in_the_field}");
    assert!(!in_the_field.contains("q Quit"), "{in_the_field}");

    harness.press(KeyCode::Tab);
    let in_the_results = footer(&harness);
    assert!(in_the_results.contains("↑↓/jk Select"), "{in_the_results}");
    assert!(in_the_results.contains("Tab Search"), "{in_the_results}");
    assert!(in_the_results.contains("Esc Close"), "{in_the_results}");
    assert!(in_the_results.contains("q Quit"), "{in_the_results}");

    harness.press(KeyCode::Esc);
    let on_the_playback_screen = footer(&harness);
    assert!(
        on_the_playback_screen.contains("/ Search"),
        "{on_the_playback_screen}"
    );
    assert!(
        on_the_playback_screen.contains("q Quit"),
        "{on_the_playback_screen}"
    );
}

#[test]
fn outside_the_field_q_quits() {
    let mut harness = Harness::launch();

    harness.press(KeyCode::Tab);
    harness.press(KeyCode::Char('q'));

    assert!(harness.has_quit());
}

#[test]
fn searches_beyond_the_rate_limit_wait_for_their_turn() {
    let mut harness = Harness::launch();
    let typing_pause = Duration::from_millis(400);

    for _ in 0..11 {
        harness.press(KeyCode::Char('a'));
        harness.advance(typing_pause);
    }
    assert_eq!(search_targets(&harness).len(), 10);
    assert!(
        spinner_beside(&harness, "tracks").is_some(),
        "{}",
        harness.screen()
    );

    harness.advance(Duration::from_secs(6));
    let targets = search_targets(&harness);
    assert_eq!(targets.len(), 11);
    assert_eq!(targets[10], format!("/search/track?q={}", "a".repeat(11)));
}

#[test]
fn escape_closes_the_search_popup_and_slash_reopens_it() {
    let mut harness = Harness::launch();

    harness.press(KeyCode::Esc);
    let screen = harness.screen();
    assert!(!screen.contains(POPUP_TITLE), "{screen}");
    assert!(screen.contains("Nothing is playing"), "{screen}");

    harness.press(KeyCode::Char('/'));
    type_text(&mut harness, "daft");
    let screen = harness.screen();
    assert!(screen.contains(POPUP_TITLE), "{screen}");
    assert!(screen.contains("daft"), "{screen}");
}
