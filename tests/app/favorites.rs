//! Favorites: the Listener marks the Track being played as a Favorite, or
//! unmarks it, and a heart on the playback screen shows which it is.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use serde_json::{Value, json};

use crate::playing::{TRACK_ID, TRACK_SECONDS, play_first_result, serve_track};
use crate::support::{
    ACCOUNT_CALL, FAVORITE_IDS, FAVORITE_IDS_CALL, Harness, Launch, REJECTED_ARL, SESSION_COOKIE,
    Upstream, read_fixture,
};

/// The gateway calls that mark and unmark a Favorite, as the Deezer layer
/// sends them.
const ADD_CALL: &str =
    "/ajax/gw-light.php?method=song.addFavorites&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";
const REMOVE_CALL: &str = "/ajax/gw-light.php?method=song.removeFavorites&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";

/// The recorded calls, with Deezer's answers.
const RECORDED_ADD: &str = "private_api/song_add_favorites.json";
const RECORDED_REMOVE: &str = "private_api/song_remove_favorites.json";

/// What the gateway answers a call made with a session it no longer accepts.
const STALE_SESSION: &str = "private_api/gw_error_invalid_api_token.json";

/// Long enough for every request held back by the rate limit, or by the
/// throttle on renewing the session, to be sent.
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);

const HEART: &str = "\u{f004}";

/// The title of the first search result, played in these tests.
const TITLE: &str = "One More Time";

/// The recorded Favorites, with Track `track_id` marked last.
fn favorite_ids_with(track_id: u64) -> Vec<u8> {
    let mut favorites: Value =
        serde_json::from_slice(&read_fixture(FAVORITE_IDS)).expect("a JSON fixture");
    let ids = favorites["results"]["data"]
        .as_array_mut()
        .expect("a list of Favorites");
    ids.push(json!({
        "SNG_ID": track_id.to_string(),
        "DATE_FAVORITE": 1_764_000_000,
        "__TYPE__": "song",
    }));
    serde_json::to_vec(&favorites).expect("JSON")
}

/// The row that names the Track being played.
fn title_row(harness: &Harness) -> String {
    let screen = harness.screen();
    screen
        .lines()
        .find(|line| line.contains(TITLE))
        .unwrap_or_else(|| panic!("no Track is shown:\n{screen}"))
        .to_owned()
}

#[test]
fn a_track_already_a_favorite_shows_a_heart_once_signed_in() {
    let mut harness = Launch::signed_in()
        .favorite_ids(favorite_ids_with(TRACK_ID))
        .start();
    serve_track(&harness);

    play_first_result(&mut harness);

    let row = title_row(&harness);
    assert!(row.contains(HEART), "{row}");
}

#[test]
fn a_track_that_is_not_a_favorite_shows_no_heart() {
    let mut harness = Harness::launch();
    serve_track(&harness);

    play_first_result(&mut harness);

    let row = title_row(&harness);
    assert!(!row.contains(HEART), "{row}");
}

/// Deezer answers `call` as it did when the web player made it.
fn accept(harness: &Harness, call: &str, recorded: &str) {
    let recorded: Value = serde_json::from_slice(&read_fixture(recorded)).expect("a JSON fixture");
    let answer = serde_json::to_vec(&recorded["response"]).expect("JSON");
    harness
        .deezer()
        .serve_body(Upstream::PrivateApi, "POST", call, answer);
}

/// The bodies of every `call` sent so far, oldest first.
fn sent(harness: &Harness, call: &str) -> Vec<Value> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == call)
        .map(|request| serde_json::from_slice(&request.body).expect("a JSON body"))
        .collect()
}

/// Plays the first search result, a Favorite already when `favorite`.
fn play(favorite: bool) -> Harness {
    let launch = Launch::signed_in();
    let launch = if favorite {
        launch.favorite_ids(favorite_ids_with(TRACK_ID))
    } else {
        launch
    };
    let mut harness = launch.start();
    serve_track(&harness);
    play_first_result(&mut harness);
    harness
}

/// What the web player sends about the first search result, started from
/// the search for "daft punk".
fn first_result_request() -> Value {
    json!({
        "IDS": [TRACK_ID.to_string()],
        "CTXT": {"id": "daft punk", "t": "search_page"},
    })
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
fn f_on_a_track_that_is_not_a_favorite_marks_it_and_shows_the_heart_before_deezer_answers() {
    let mut harness = play(false);
    accept(&harness, ADD_CALL, RECORDED_ADD);
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", ADD_CALL);

    harness.press(KeyCode::Char('f'));

    let row = title_row(&harness);
    assert!(row.contains(HEART), "{row}");
    assert_eq!(sent(&harness, ADD_CALL), vec![first_result_request()]);
    harness
        .deezer()
        .release(Upstream::PrivateApi, "POST", ADD_CALL);
    harness.advance(Duration::from_millis(10));
    let row = title_row(&harness);
    assert!(row.contains(HEART), "{row}");
    assert!(sent(&harness, REMOVE_CALL).is_empty());
}

#[test]
fn f_on_a_favorite_unmarks_it_and_hides_the_heart_before_deezer_answers() {
    let mut harness = play(true);
    accept(&harness, REMOVE_CALL, RECORDED_REMOVE);
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", REMOVE_CALL);

    harness.press(KeyCode::Char('f'));

    let row = title_row(&harness);
    assert!(!row.contains(HEART), "{row}");
    assert_eq!(sent(&harness, REMOVE_CALL), vec![first_result_request()]);
    harness
        .deezer()
        .release(Upstream::PrivateApi, "POST", REMOVE_CALL);
    harness.advance(Duration::from_millis(10));
    let row = title_row(&harness);
    assert!(!row.contains(HEART), "{row}");
    assert!(sent(&harness, ADD_CALL).is_empty());
}

#[test]
fn f_twice_marks_then_unmarks_the_track_in_that_order() {
    let mut harness = play(false);
    accept(&harness, ADD_CALL, RECORDED_ADD);
    accept(&harness, REMOVE_CALL, RECORDED_REMOVE);

    harness.press(KeyCode::Char('f'));
    harness.press(KeyCode::Char('f'));

    let row = title_row(&harness);
    assert!(!row.contains(HEART), "{row}");
    let calls: Vec<_> = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .map(|request| request.target)
        .filter(|target| target == ADD_CALL || target == REMOVE_CALL)
        .collect();
    assert_eq!(calls, vec![ADD_CALL, REMOVE_CALL]);
}

#[test]
fn a_mark_deezer_refuses_takes_the_heart_away_again_and_says_so() {
    let mut harness = play(false);
    harness.deezer().serve_body(
        Upstream::PrivateApi,
        "POST",
        ADD_CALL,
        br#"{"error": {"ERROR": "Refused"}, "results": {}}"#.to_vec(),
    );

    harness.press(KeyCode::Char('f'));

    let screen = harness.screen();
    assert!(!title_row(&harness).contains(HEART), "{screen}");
    assert!(
        screen.contains("“One More Time” could not be added to your Favorites"),
        "{screen}"
    );
}

#[test]
fn an_unmark_that_cannot_reach_deezer_puts_the_heart_back_and_says_so() {
    let mut harness = play(true);
    harness.deezer().go_offline();

    harness.press(KeyCode::Char('f'));

    let screen = harness.screen();
    assert!(title_row(&harness).contains(HEART), "{screen}");
    assert!(
        screen.contains("“One More Time” could not be removed from your Favorites"),
        "{screen}"
    );
}

#[test]
fn f_with_no_track_started_sends_nothing() {
    let mut harness = Harness::launch();
    harness.press(KeyCode::Esc);

    harness.press(KeyCode::Char('f'));
    harness.advance(RATE_LIMIT_WINDOW);

    assert!(sent(&harness, ADD_CALL).is_empty());
    assert!(sent(&harness, REMOVE_CALL).is_empty());
}

#[test]
fn a_mark_refused_for_an_expired_arl_leads_to_the_sign_in_screen_once_the_track_ends() {
    let mut harness = play(false);
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", ADD_CALL, STALE_SESSION);
    harness.deezer().serve_with_cookie(
        Upstream::PrivateApi,
        "POST",
        ACCOUNT_CALL,
        REJECTED_ARL,
        SESSION_COOKIE,
    );

    harness.press(KeyCode::Char('f'));
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    let screen = harness.screen();
    assert!(screen.contains("expired or was revoked"), "{screen}");
}

#[test]
fn favorites_refused_for_a_stale_session_are_read_again_once_the_session_is_renewed() {
    let mut harness = Launch::signed_in()
        .favorite_ids(read_fixture(STALE_SESSION))
        .start();
    harness.deezer().serve_body(
        Upstream::PrivateApi,
        "POST",
        FAVORITE_IDS_CALL,
        favorite_ids_with(TRACK_ID),
    );
    serve_track(&harness);

    harness.advance(RATE_LIMIT_WINDOW);
    play_first_result(&mut harness);

    let row = title_row(&harness);
    assert!(row.contains(HEART), "{row}");
}

#[test]
fn the_footer_lists_f_while_a_track_plays() {
    let harness = play(false);

    let footer = footer(&harness);
    assert!(footer.contains("f Favorite"), "{footer}");
}
