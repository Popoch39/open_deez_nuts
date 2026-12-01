//! The Library: the Listener's Favorites and Playlists, browsed and played
//! from a popup.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use serde_json::Value;

use crate::listens::{accept_listens, listens};
use crate::mix::{
    AERODYNAMIC, MIX_CALL, RATE_LIMIT_WINDOW, RECORDED_MIX, next_line, serve_media_of,
    starts_with_samples_of,
};
use crate::playing::LIST_DATA_CALL;
use crate::search::{TOKYO_NIGHT_COMMENT, position_of};
use crate::support::{
    ACCOUNT_CALL, FAVORITE_IDS, FAVORITE_IDS_CALL, Harness, REJECTED_ARL, SESSION_COOKIE,
    SyntheticMedia, Upstream, read_fixture,
};

/// 45 Favorites: two batches of Tracks to load.
const RECORDED_FAVORITE_IDS: &str = FAVORITE_IDS;

const LIBRARY_TITLE: &str = "\u{f02d} Library";
const LIBRARY_KEY: KeyCode = KeyCode::Char('b');

/// Closes the search popup the application starts with, then opens the
/// Library.
fn open_library(harness: &mut Harness) {
    harness.press(KeyCode::Esc);
    harness.press(LIBRARY_KEY);
}

fn serve_favorite_ids(harness: &Harness, fixture: &str) {
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", FAVORITE_IDS_CALL, fixture);
}

/// The Favorites newest first, as the recorded fixtures list them.
const LA_CHEVRE: u64 = 4007826131;
const HOLY_WARS: u64 = 3089048;
/// The fifth and last Track of the second batch, the first of the first.
const SULTANS_OF_SWING: u64 = 2263033;
/// The oldest Favorite, last in the list.
const SELF_CARE: u64 = 533802022;

/// The Favorites' ids, and their Tracks in the two batches the web player
/// asks for them in, told apart by their first id.
fn serve_favorites(harness: &Harness) {
    serve_favorite_ids(harness, RECORDED_FAVORITE_IDS);
    for (first, fixture) in [
        (
            SELF_CARE,
            "private_api/song_get_list_data_favorites_batch1.json",
        ),
        (
            SULTANS_OF_SWING,
            "private_api/song_get_list_data_favorites_batch2.json",
        ),
    ] {
        harness.deezer().serve_body_matching(
            Upstream::PrivateApi,
            "POST",
            LIST_DATA_CALL,
            &format!("[\"{first}\""),
            read_fixture(fixture),
        );
    }
}

/// The gateway call that lists the Listener's Playlists.
const PLAYLISTS_CALL: &str =
    "/ajax/gw-light.php?method=deezer.pageProfile&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";
/// The gateway call that lists the Tracks of a Playlist.
const PLAYLIST_TRACKS_CALL: &str =
    "/ajax/gw-light.php?method=playlist.getSongs&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";
/// Five Playlists, created and followed; the last is the one of
/// [`RECORDED_PLAYLIST_TRACKS`].
const RECORDED_PLAYLISTS: &str = "private_api/page_profile_playlists.json";
const RECORDED_PLAYLIST_TRACKS: &str = "private_api/playlist_get_songs.json";
/// The Playlist of [`RECORDED_PLAYLIST_TRACKS`], sixth of the Library
/// entries after the Favorites and four other Playlists.
const BLIND_TEST: u64 = 9382099262;
const BLIND_TEST_ENTRY: usize = 5;
/// The Tracks of [`BLIND_TEST`], in its order.
const THE_LOGICAL_SONG: u64 = 2503274;
/// Only playable through its `FALLBACK`, [`ANOTHER_BRICK_FALLBACK`].
const ANOTHER_BRICK_IN_THE_WALL: u64 = 477950852;
const ANOTHER_BRICK_FALLBACK: u64 = 116914284;
const VIDEO_KILLED_THE_RADIO_STAR: u64 = 2509817;
/// Unavailable, without a `FALLBACK`: last of [`BLIND_TEST`].
const DESOLE_POUR_HIER_SOIR: &str = "Désolé pour hier soir";
const DESOLE_POUR_HIER_SOIR_ENTRY: usize = 3;

fn serve_playlists(harness: &Harness, fixture: &str) {
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", PLAYLISTS_CALL, fixture);
}

/// The Library with its Playlists, and the Tracks of [`BLIND_TEST`].
fn serve_library(harness: &Harness) {
    serve_favorite_ids(harness, RECORDED_FAVORITE_IDS);
    serve_playlists(harness, RECORDED_PLAYLISTS);
    harness.deezer().serve(
        Upstream::PrivateApi,
        "POST",
        PLAYLIST_TRACKS_CALL,
        RECORDED_PLAYLIST_TRACKS,
    );
}

/// Opens the Library, then [`BLIND_TEST`].
fn open_blind_test(harness: &mut Harness) {
    open_library(harness);
    for _ in 0..BLIND_TEST_ENTRY {
        harness.press(KeyCode::Down);
    }
    harness.press(KeyCode::Enter);
}

/// The bodies of the requests sent for `target`.
fn bodies_sent(harness: &Harness, target: &str) -> Vec<Value> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == target)
        .map(|request| serde_json::from_slice(&request.body).expect("a JSON body"))
        .collect()
}

/// Long enough for a Track served by `serve_media_of` to end.
const MIX_TRACK: Duration = Duration::from_secs(31);

/// Opens the Library, then the Favorites.
fn open_favorites(harness: &mut Harness) {
    open_library(harness);
    harness.press(KeyCode::Enter);
}

/// The batches of Favorites asked for, as the bodies sent.
fn favorite_batches(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == LIST_DATA_CALL)
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .filter(|body| body.contains("[\""))
        .collect()
}

fn favorite_id_requests(harness: &Harness) -> usize {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .iter()
        .filter(|request| request.target == FAVORITE_IDS_CALL)
        .count()
}

/// Where `text` first appears on screen, as a row.
fn row_of(screen: &str, text: &str) -> Option<usize> {
    screen.lines().position(|line| line.contains(text))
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
fn a_key_opens_the_library_with_the_favorites_first() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);

    open_library(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains(LIBRARY_TITLE), "{screen}");
    let favorites = screen
        .lines()
        .position(|line| line.contains("Favorites"))
        .expect(&screen);
    let details = screen.lines().nth(favorites + 1).unwrap_or_default();
    assert!(details.contains("45 Tracks"), "{screen}");
}

#[test]
fn escape_closes_the_library() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);
    open_library(&mut harness);

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(!screen.contains(LIBRARY_TITLE), "{screen}");
    assert!(screen.contains("Nothing is playing"), "{screen}");
}

#[test]
fn the_library_key_closes_the_library_too() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);
    open_library(&mut harness);

    harness.press(LIBRARY_KEY);

    let screen = harness.screen();
    assert!(!screen.contains(LIBRARY_TITLE), "{screen}");
}

#[test]
fn enter_on_the_favorites_lists_all_their_tracks_newest_first() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);

    open_favorites(&mut harness);

    let screen = harness.screen();
    let newest = row_of(&screen, "La Chèvre").expect(&screen);
    let next = row_of(&screen, "Holy Wars").expect(&screen);
    assert!(newest < next, "{screen}");
    assert_eq!(favorite_batches(&harness).len(), 2);
}

#[test]
fn the_selection_moves_down_the_favorites_with_the_arrows_and_vim_keys() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    let holy_wars = serve_media_of(&harness, HOLY_WARS);
    open_favorites(&mut harness);

    harness.press(KeyCode::Down);
    harness.press(KeyCode::Char('j'));
    harness.press(KeyCode::Char('k'));
    harness.press(KeyCode::Enter);

    let screen = harness.screen();
    assert!(!screen.contains(LIBRARY_TITLE), "{screen}");
    assert!(screen.contains("Holy Wars"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &holy_wars
    ));
}

#[test]
fn escape_in_the_favorites_goes_back_to_the_library_entries() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    open_favorites(&mut harness);

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(screen.contains(LIBRARY_TITLE), "{screen}");
    assert!(screen.contains("45 Tracks"), "{screen}");
    assert!(!screen.contains("La Chèvre"), "{screen}");
}

#[test]
fn starting_a_favorite_plays_it_and_queues_the_following_favorites_in_order() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    let la_chevre = serve_media_of(&harness, LA_CHEVRE);
    let holy_wars = serve_media_of(&harness, HOLY_WARS);
    open_favorites(&mut harness);

    harness.press(KeyCode::Enter);

    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &la_chevre
    ));
    assert!(
        next_line(&harness).contains("Holy Wars"),
        "{}",
        harness.screen()
    );
    harness.press(KeyCode::Char('u'));
    let screen = harness.screen();
    let first = row_of(&screen, "Holy Wars").expect(&screen);
    let second = row_of(&screen, "Losing My Religion").expect(&screen);
    assert!(first < second, "{screen}");
    harness.press(KeyCode::Esc);

    harness.advance(MIX_TRACK);

    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &holy_wars
    ));
    assert!(
        next_line(&harness).contains("Losing My Religion"),
        "{}",
        harness.screen()
    );
}

#[test]
fn the_favorites_are_all_loaded_before_they_are_queued() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    serve_media_of(&harness, SULTANS_OF_SWING);
    open_favorites(&mut harness);
    for _ in 0..4 {
        harness.press(KeyCode::Down);
    }

    harness.press(KeyCode::Enter);

    // The last Track of the second batch is followed by the newest of the
    // first.
    assert!(
        next_line(&harness).contains("Cigarette 2 haine"),
        "{}",
        harness.screen()
    );
}

#[test]
fn a_mix_takes_over_after_the_last_favorite() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    serve_media_of(&harness, SELF_CARE);
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);
    let aerodynamic = serve_media_of(&harness, AERODYNAMIC);
    open_favorites(&mut harness);
    for _ in 0..44 {
        harness.press(KeyCode::Char('j'));
    }

    harness.press(KeyCode::Enter);
    harness.advance(MIX_TRACK);

    let mix_request = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .find(|request| request.target == MIX_CALL)
        .expect("a Mix was asked for");
    let body = String::from_utf8_lossy(&mix_request.body);
    assert!(
        body.contains(&format!("\"sng_id\":\"{SELF_CARE}\"")),
        "{body}"
    );
    assert!(
        harness.screen().contains("Aerodynamic"),
        "{}",
        harness.screen()
    );
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
}

#[test]
fn a_favorite_is_reported_as_played_from_the_playlist_of_the_favorites() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    serve_media_of(&harness, LA_CHEVRE);
    accept_listens(&harness);
    open_favorites(&mut harness);
    harness.press(KeyCode::Enter);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    harness.advance(Duration::from_secs(10));

    let listens = listens(&harness);
    assert_eq!(listens.len(), 1, "{listens:?}");
    assert_eq!(listens[0]["media"]["id"], LA_CHEVRE.to_string());
    assert_eq!(listens[0]["ctxt"]["t"], "playlist_page");
    assert_eq!(listens[0]["ctxt"]["id"], "9876543210");
}

#[test]
fn the_library_shows_it_is_loading_until_deezer_answers() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", FAVORITE_IDS_CALL);

    open_library(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Loading"), "{screen}");
    assert!(!screen.contains("45 Tracks"), "{screen}");

    harness
        .deezer()
        .release(Upstream::PrivateApi, "POST", FAVORITE_IDS_CALL);
    harness.wait_until(|harness| harness.screen().contains("45 Tracks"));
}

#[test]
fn the_favorites_show_they_are_loading_until_all_their_tracks_have_come() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", LIST_DATA_CALL);

    open_favorites(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Loading your Favorites"), "{screen}");
    assert!(!screen.contains("La Chèvre"), "{screen}");
}

#[test]
fn no_favorites_are_explained_rather_than_shown_as_an_empty_list() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, "private_api/song_get_favorite_ids_empty.json");

    open_library(&mut harness);
    assert!(
        harness.screen().contains("0 Tracks"),
        "{}",
        harness.screen()
    );
    harness.press(KeyCode::Enter);

    let screen = harness.screen();
    assert!(screen.contains("No Favorites yet"), "{screen}");
    assert!(favorite_batches(&harness).is_empty());
}

#[test]
fn a_library_that_cannot_be_loaded_says_so() {
    let mut harness = Harness::launch();
    harness.deezer().serve_body(
        Upstream::PrivateApi,
        "POST",
        FAVORITE_IDS_CALL,
        b"not what Deezer sends".to_vec(),
    );

    open_library(&mut harness);

    let screen = harness.screen();
    assert!(
        screen.contains("Your Library could not be loaded"),
        "{screen}"
    );
}

#[test]
fn reopening_the_library_fetches_it_again() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);
    open_library(&mut harness);
    let first_opening = favorite_id_requests(&harness);

    harness.press(KeyCode::Esc);
    harness.press(LIBRARY_KEY);

    assert_eq!(favorite_id_requests(&harness), first_opening + 1);
}

#[test]
fn a_session_refused_while_loading_the_library_leads_to_the_arl_expiry_flow() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, "private_api/gw_error_invalid_api_token.json");
    harness.deezer().serve_with_cookie(
        Upstream::PrivateApi,
        "POST",
        ACCOUNT_CALL,
        REJECTED_ARL,
        SESSION_COOKIE,
    );

    open_library(&mut harness);
    harness.advance(RATE_LIMIT_WINDOW);

    let screen = harness.screen();
    assert!(screen.contains("Sign in to Deezer"), "{screen}");
    assert!(screen.contains("expired or was revoked"), "{screen}");
}

#[test]
fn the_playback_footer_offers_the_key_that_opens_the_library() {
    let mut harness = Harness::launch();

    harness.press(KeyCode::Esc);

    let footer = footer(&harness);
    assert!(footer.contains("b Library"), "{footer}");
}

#[test]
fn the_footer_lists_the_keys_of_the_library() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    open_library(&mut harness);
    let in_the_entries = footer(&harness);
    assert!(in_the_entries.contains("Enter Open"), "{in_the_entries}");
    assert!(in_the_entries.contains("Esc Close"), "{in_the_entries}");

    harness.press(KeyCode::Enter);

    let in_the_favorites = footer(&harness);
    assert!(
        in_the_favorites.contains("Enter Play"),
        "{in_the_favorites}"
    );
    assert!(in_the_favorites.contains("Esc Back"), "{in_the_favorites}");
}

#[test]
fn the_library_key_stays_in_the_footer_while_a_track_plays_with_another_up_next() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    serve_media_of(&harness, LA_CHEVRE);
    open_favorites(&mut harness);

    harness.press(KeyCode::Enter);

    let footer = footer(&harness);
    assert!(footer.contains("b Library"), "{footer}");
}

#[test]
fn the_library_lists_the_playlists_below_the_favorites_with_their_track_counts() {
    let mut harness = Harness::launch();
    serve_library(&harness);

    open_library(&mut harness);

    let screen = harness.screen();
    let favorites = row_of(&screen, "Favorites").expect(&screen);
    let created = row_of(&screen, "Mon Top 2023").expect(&screen);
    let followed = row_of(&screen, "Metal Workout").expect(&screen);
    assert!(favorites < followed && followed < created, "{screen}");
    let details = screen.lines().nth(followed + 1).unwrap_or_default();
    assert!(details.contains("80 Tracks"), "{screen}");
    let blind_test = row_of(&screen, "Blind test 70, 80, 90").expect(&screen);
    let details = screen.lines().nth(blind_test + 1).unwrap_or_default();
    assert!(details.contains("366 Tracks"), "{screen}");
}

#[test]
fn the_playlists_are_asked_for_as_those_of_the_listener() {
    let mut harness = Harness::launch();
    serve_library(&harness);

    open_library(&mut harness);

    let bodies = bodies_sent(&harness, PLAYLISTS_CALL);
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["USER_ID"], "1000000001");
    assert_eq!(bodies[0]["tab"], "playlists");
}

#[test]
fn enter_on_a_playlist_lists_its_tracks_in_order() {
    let mut harness = Harness::launch();
    serve_library(&harness);

    open_blind_test(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Blind test 70, 80, 90"), "{screen}");
    let first = row_of(&screen, "The Logical Song").expect(&screen);
    let second = row_of(&screen, "Another Brick In The Wall").expect(&screen);
    let third = row_of(&screen, "Video Killed The Radio Star").expect(&screen);
    assert!(first < second && second < third, "{screen}");
    let bodies = bodies_sent(&harness, PLAYLIST_TRACKS_CALL);
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["playlist_id"], BLIND_TEST.to_string());
}

#[test]
fn a_playlist_is_asked_for_whole_in_one_request() {
    let mut harness = Harness::launch();
    serve_library(&harness);

    open_blind_test(&mut harness);

    let bodies = bodies_sent(&harness, PLAYLIST_TRACKS_CALL);
    assert_eq!(bodies[0]["start"], 0);
    assert!(
        bodies[0]["nb"].as_u64().is_some_and(|nb| nb >= 10_000),
        "{bodies:?}"
    );
}

#[test]
fn escape_in_a_playlist_goes_back_to_the_library_entries() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    open_blind_test(&mut harness);

    harness.press(KeyCode::Esc);

    let screen = harness.screen();
    assert!(screen.contains("366 Tracks"), "{screen}");
    assert!(!screen.contains("The Logical Song"), "{screen}");
}

#[test]
fn a_playlist_shows_it_is_loading_until_its_tracks_have_come() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", PLAYLIST_TRACKS_CALL);

    open_blind_test(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Loading the Tracks"), "{screen}");
    assert!(!screen.contains("The Logical Song"), "{screen}");
}

#[test]
fn starting_a_playlist_track_plays_it_and_queues_the_rest_of_the_playlist_in_order() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    let the_logical_song = serve_media_of(&harness, THE_LOGICAL_SONG);
    open_blind_test(&mut harness);

    harness.press(KeyCode::Enter);

    let screen = harness.screen();
    assert!(!screen.contains(LIBRARY_TITLE), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &the_logical_song
    ));
    assert!(
        next_line(&harness).contains("Another Brick In The Wall"),
        "{}",
        harness.screen()
    );
    harness.press(KeyCode::Char('u'));
    let screen = harness.screen();
    let first = row_of(&screen, "Another Brick In The Wall").expect(&screen);
    let second = row_of(&screen, "Video Killed The Radio Star").expect(&screen);
    assert!(first < second, "{screen}");
}

/// [`RECORDED_PLAYLIST_TRACKS`] cut after [`VIDEO_KILLED_THE_RADIO_STAR`].
fn playlist_ending_with_video_killed_the_radio_star() -> Vec<u8> {
    let mut playlist: Value =
        serde_json::from_slice(&read_fixture(RECORDED_PLAYLIST_TRACKS)).expect("a JSON fixture");
    let tracks = playlist["results"]["data"]
        .as_array_mut()
        .expect("a list of Tracks");
    tracks.truncate(3);
    serde_json::to_vec(&playlist).expect("JSON")
}

#[test]
fn a_mix_takes_over_after_the_last_track_of_a_playlist() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);
    serve_playlists(&harness, RECORDED_PLAYLISTS);
    harness.deezer().serve_body(
        Upstream::PrivateApi,
        "POST",
        PLAYLIST_TRACKS_CALL,
        playlist_ending_with_video_killed_the_radio_star(),
    );
    serve_media_of(&harness, VIDEO_KILLED_THE_RADIO_STAR);
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);
    let aerodynamic = serve_media_of(&harness, AERODYNAMIC);
    open_blind_test(&mut harness);
    harness.press(KeyCode::Char('j'));
    harness.press(KeyCode::Char('j'));

    harness.press(KeyCode::Enter);
    harness.advance(MIX_TRACK);

    let mix_request = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .find(|request| request.target == MIX_CALL)
        .expect("a Mix was asked for");
    let body = String::from_utf8_lossy(&mix_request.body);
    assert!(
        body.contains(&format!("\"sng_id\":\"{VIDEO_KILLED_THE_RADIO_STAR}\"")),
        "{body}"
    );
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
}

#[test]
fn a_playlist_track_is_reported_as_played_from_its_playlist() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    serve_media_of(&harness, THE_LOGICAL_SONG);
    accept_listens(&harness);
    open_blind_test(&mut harness);
    harness.press(KeyCode::Enter);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    harness.advance(Duration::from_secs(10));

    let listens = listens(&harness);
    assert_eq!(listens.len(), 1, "{listens:?}");
    assert_eq!(listens[0]["media"]["id"], THE_LOGICAL_SONG.to_string());
    assert_eq!(listens[0]["ctxt"]["t"], "playlist_page");
    // A number, as the web player sends it for a Playlist.
    assert_eq!(listens[0]["ctxt"]["id"], BLIND_TEST);
}

#[test]
fn a_library_without_playlists_says_so() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);
    serve_playlists(&harness, "private_api/page_profile_playlists_empty.json");

    open_library(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("45 Tracks"), "{screen}");
    assert!(screen.contains("No Playlists yet"), "{screen}");
}

#[test]
fn playlists_that_cannot_be_loaded_say_so() {
    let mut harness = Harness::launch();
    serve_favorite_ids(&harness, RECORDED_FAVORITE_IDS);
    harness.deezer().serve_body(
        Upstream::PrivateApi,
        "POST",
        PLAYLISTS_CALL,
        b"not what Deezer sends".to_vec(),
    );

    open_library(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("45 Tracks"), "{screen}");
    assert!(
        screen.contains("Your Library could not be loaded"),
        "{screen}"
    );
}

#[test]
fn reopening_the_library_fetches_the_playlists_again() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    open_library(&mut harness);

    harness.press(KeyCode::Esc);
    harness.press(LIBRARY_KEY);

    assert_eq!(bodies_sent(&harness, PLAYLISTS_CALL).len(), 2);
}

#[test]
fn an_unavailable_playlist_track_is_drawn_greyed() {
    let mut harness = Harness::launch();
    serve_library(&harness);

    open_blind_test(&mut harness);

    let (x, y) = position_of(&harness, DESOLE_POUR_HIER_SOIR);
    assert_eq!(harness.cell(x, y).fg, TOKYO_NIGHT_COMMENT);
    let (x, y) = position_of(&harness, "Another Brick In The Wall");
    assert_ne!(harness.cell(x, y).fg, TOKYO_NIGHT_COMMENT);
}

#[test]
fn enter_on_an_unavailable_playlist_track_starts_nothing() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    open_blind_test(&mut harness);
    for _ in 0..DESOLE_POUR_HIER_SOIR_ENTRY {
        harness.press(KeyCode::Down);
    }

    harness.press(KeyCode::Enter);

    let screen = harness.screen();
    assert!(screen.contains(LIBRARY_TITLE), "{screen}");
    assert!(bodies_sent(&harness, LIST_DATA_CALL).is_empty());
    assert!(harness.audio().samples().is_empty());
}

#[test]
fn starting_a_playlist_track_queues_only_the_available_tracks_after_it() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    serve_media_of(&harness, THE_LOGICAL_SONG);
    open_blind_test(&mut harness);

    harness.press(KeyCode::Enter);
    harness.press(KeyCode::Char('u'));

    let screen = harness.screen();
    assert!(screen.contains("Video Killed The Radio Star"), "{screen}");
    assert!(!screen.contains(DESOLE_POUR_HIER_SOIR), "{screen}");
}

/// The second batch of Favorites with [`HOLY_WARS`] unavailable, as Deezer
/// lists a Track without rights and without a `FALLBACK`.
fn favorites_batch2_without_holy_wars() -> Vec<u8> {
    let mut batch: Value = serde_json::from_slice(&read_fixture(
        "private_api/song_get_list_data_favorites_batch2.json",
    ))
    .expect("a JSON fixture");
    let tracks = batch["results"]["data"]
        .as_array_mut()
        .expect("a list of Tracks");
    let holy_wars = tracks
        .iter_mut()
        .find(|track| track["SNG_ID"].as_str().and_then(|id| id.parse().ok()) == Some(HOLY_WARS))
        .expect("Holy Wars is in the second batch");
    holy_wars["RIGHTS"] = serde_json::json!({});
    serde_json::to_vec(&batch).expect("JSON")
}

#[test]
fn an_unavailable_favorite_is_greyed_and_left_out_of_the_queue() {
    let mut harness = Harness::launch();
    serve_favorites(&harness);
    harness.deezer().serve_body_matching(
        Upstream::PrivateApi,
        "POST",
        LIST_DATA_CALL,
        &format!("[\"{SULTANS_OF_SWING}\""),
        favorites_batch2_without_holy_wars(),
    );
    serve_media_of(&harness, LA_CHEVRE);
    open_favorites(&mut harness);
    let (x, y) = position_of(&harness, "Holy Wars");
    assert_eq!(harness.cell(x, y).fg, TOKYO_NIGHT_COMMENT);

    harness.press(KeyCode::Enter);

    assert!(
        next_line(&harness).contains("Losing My Religion"),
        "{}",
        harness.screen()
    );
}

/// Serves [`ANOTHER_BRICK_IN_THE_WALL`]'s Track data as Deezer describes it,
/// with its `FALLBACK`, and the media of that fallback alone.
fn serve_another_brick_through_its_fallback(harness: &Harness) -> SyntheticMedia {
    let fallback = serve_media_of(harness, ANOTHER_BRICK_FALLBACK);
    let playlist: Value =
        serde_json::from_slice(&read_fixture(RECORDED_PLAYLIST_TRACKS)).expect("a JSON fixture");
    let mut another_brick = playlist["results"]["data"][1].clone();
    another_brick["TRACK_TOKEN"] = format!("FAKE_TRACK_TOKEN_{ANOTHER_BRICK_IN_THE_WALL}").into();
    another_brick["FALLBACK"]["TRACK_TOKEN"] =
        format!("FAKE_TRACK_TOKEN_{ANOTHER_BRICK_FALLBACK}").into();
    let list_data = serde_json::json!({"error": [], "results": {"data": [another_brick]}});
    harness.deezer().serve_body_matching(
        Upstream::PrivateApi,
        "POST",
        LIST_DATA_CALL,
        &format!("[{ANOTHER_BRICK_IN_THE_WALL}]"),
        serde_json::to_vec(&list_data).expect("JSON"),
    );
    fallback
}

#[test]
fn a_track_available_only_through_its_fallback_plays_the_fallback() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    let fallback = serve_another_brick_through_its_fallback(&harness);
    open_blind_test(&mut harness);
    harness.press(KeyCode::Down);

    harness.press(KeyCode::Enter);

    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &fallback
    ));
    assert!(
        harness.screen().contains("Another Brick In The Wall"),
        "{}",
        harness.screen()
    );
}

#[test]
fn a_track_played_through_its_fallback_is_reported_as_a_listen_of_the_fallback() {
    let mut harness = Harness::launch();
    serve_library(&harness);
    serve_another_brick_through_its_fallback(&harness);
    accept_listens(&harness);
    open_blind_test(&mut harness);
    harness.press(KeyCode::Down);
    harness.press(KeyCode::Enter);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    harness.advance(Duration::from_secs(10));

    let listens = listens(&harness);
    assert_eq!(listens.len(), 1, "{listens:?}");
    assert_eq!(
        listens[0]["media"]["id"],
        ANOTHER_BRICK_FALLBACK.to_string()
    );
    assert_eq!(listens[0]["ctxt"]["id"], BLIND_TEST);
}
