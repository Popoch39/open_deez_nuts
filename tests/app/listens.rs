use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use serde_json::Value;

use crate::mix::{AERODYNAMIC, RECORDED_MIX, serve_track_and_mix};
use crate::playing::{
    PAUSE, TRACK_ID, TRACK_SECONDS, play_first_result, recorded_media_urls, serve_media,
    serve_track,
};
use crate::support::{
    ACCOUNT_CALL, CLOCK_START_UNIX_SECONDS, Harness, SESSION_COOKIE, TEST_ARL, Upstream,
    read_fixture, synthetic_media, synthetic_mp3,
};

/// The gateway call that reports a Listen, as the Deezer layer sends it.
pub(crate) const LISTEN_CALL: &str =
    "/ajax/gw-light.php?method=log.listen&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";
/// The Listen the web player sent in the prototype, with Deezer's answer.
const RECORDED_LISTEN: &str = "private_api/listen_report.json";

fn recorded_listen() -> Value {
    serde_json::from_slice(&read_fixture(RECORDED_LISTEN)).expect("a JSON fixture")
}

/// Deezer accepts Listens with the answer it gave in the prototype.
pub(crate) fn accept_listens(harness: &Harness) {
    let answer = serde_json::to_vec(&recorded_listen()["response"]).expect("JSON");
    harness
        .deezer()
        .serve_body(Upstream::PrivateApi, "POST", LISTEN_CALL, answer);
}

/// The `params` of every Listen reported so far, oldest first.
pub(crate) fn listens(harness: &Harness) -> Vec<Value> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == LISTEN_CALL)
        .map(|request| {
            let body: Value = serde_json::from_slice(&request.body).expect("a JSON Listen");
            body["params"].clone()
        })
        .collect()
}

/// Whether `id`, a Track id as Deezer writes it in JSON, is `track_id`.
fn names_track(id: &Value, track_id: u64) -> bool {
    id.as_str().and_then(|id| id.parse().ok()) == Some(track_id)
}

fn only_listen(harness: &Harness) -> Value {
    let listens = listens(harness);
    assert_eq!(listens.len(), 1, "{listens:?}");
    listens[0].clone()
}

/// Plays the first result again, in place of what is playing.
fn play_first_result_again(harness: &mut Harness) {
    harness.press(KeyCode::Char('/'));
    harness.press(KeyCode::Enter);
}

#[test]
fn a_track_heard_to_its_end_is_reported_as_one_listen_when_it_ends() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(2));
    assert!(listens(&harness).is_empty());

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64));
    let listen = only_listen(&harness);
    assert_eq!(listen["media"]["id"], TRACK_ID.to_string());
    assert_eq!(listen["media"]["type"], "song");
    assert_eq!(listen["media"]["format"], "FLAC");
    assert_eq!(listen["lt"], TRACK_SECONDS);
    assert_eq!(
        listen["ts_listen"],
        CLOCK_START_UNIX_SECONDS + PAUSE.as_secs()
    );
    assert_eq!(listen["ctxt"]["t"], "search_page");
    assert_eq!(listen["ctxt"]["id"], "daft punk");
    assert_eq!(listen["stat"]["pause"], 0);
    assert!(listen.get("next_media").is_none(), "{listen}");

    harness.advance(Duration::from_secs(10));
    assert_eq!(listens(&harness).len(), 1);
}

#[test]
fn a_listen_names_the_format_the_track_was_played_in() {
    let mut harness = Harness::launch();
    let media_urls = String::from_utf8(read_fixture("media/get_url_mp3_320_derived.json"))
        .expect("UTF-8 fixture");
    serve_media(&harness, &media_urls, synthetic_mp3(TRACK_ID, 2));
    accept_listens(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(3));

    assert_eq!(only_listen(&harness)["media"]["format"], "MP3_320");
}

#[test]
fn a_listen_is_sent_with_the_session_and_shaped_like_the_web_players() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    let request = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .find(|request| request.target == LISTEN_CALL)
        .expect("a Listen was reported");
    let cookie = request.header("cookie").expect("a cookie was sent");
    assert!(cookie.contains(&format!("arl={TEST_ARL}")), "{cookie}");
    assert!(cookie.contains(SESSION_COOKIE), "{cookie}");

    let listen = only_listen(&harness);
    let recorded = recorded_listen()["request"]["params"].clone();
    let keys = |value: &Value| {
        let mut keys: Vec<String> = value
            .as_object()
            .expect("an object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&listen), keys(&recorded));
    for field in ["type", "payload", "ls", "is_shuffle"] {
        assert_eq!(listen[field], recorded[field], "{field}");
    }
    assert_eq!(listen["stat"]["seek"], recorded["stat"]["seek"]);
    assert_eq!(listen["stat"]["sync"], recorded["stat"]["sync"]);
    assert_eq!(keys(&listen["stat"]), keys(&recorded["stat"]));
    assert_eq!(keys(&listen["media"]), keys(&recorded["media"]));
    assert_eq!(keys(&listen["ctxt"]), keys(&recorded["ctxt"]));
    assert_uuid_v4(listen["stream_id"].as_str().expect("a string"));
}

fn assert_uuid_v4(text: &str) {
    let groups: Vec<&str> = text.split('-').collect();
    assert_eq!(
        groups.iter().map(|group| group.len()).collect::<Vec<_>>(),
        [8, 4, 4, 4, 12],
        "{text}"
    );
    assert!(
        text.chars()
            .all(|character| character == '-' || matches!(character, '0'..='9' | 'a'..='f')),
        "{text}"
    );
    assert!(groups[2].starts_with('4'), "{text}");
    assert!(groups[3].starts_with(['8', '9', 'a', 'b']), "{text}");
}

#[test]
fn starting_another_track_reports_the_one_it_replaces_and_names_the_next() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    play_first_result_again(&mut harness);

    let listen = only_listen(&harness);
    assert_eq!(listen["lt"], 2);
    assert_eq!(listen["next_media"]["media"]["id"], TRACK_ID.to_string());
    assert_eq!(listen["next_media"]["media"]["type"], "song");

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));
    // The Mix asked for by each Track used up the rate limit: the second
    // Listen waits for its turn.
    harness.advance(Duration::from_secs(10));
    let listens = listens(&harness);
    assert_eq!(listens.len(), 2, "{listens:?}");
    assert_eq!(listens[1]["lt"], TRACK_SECONDS);
    assert_eq!(
        listens[1]["ts_listen"],
        CLOCK_START_UNIX_SECONDS + PAUSE.as_secs() + 2
    );
    assert_ne!(listens[0]["stream_id"], listens[1]["stream_id"]);
    assert_eq!(harness.audio().samples(), media.samples);
}

#[test]
fn a_track_the_mix_takes_over_from_names_the_mix_track_as_the_next() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));
    // The search, the Mix and the next Track's media used up the rate
    // limit: the Listen waits for its turn.
    harness.advance(Duration::from_secs(10));

    let listen = only_listen(&harness);
    assert_eq!(listen["media"]["id"], TRACK_ID.to_string());
    assert_eq!(listen["lt"], TRACK_SECONDS);
    assert_eq!(listen["next_media"]["media"]["id"], AERODYNAMIC.to_string());
}

#[test]
fn skipping_to_the_next_track_reports_the_one_skipped() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('n'));
    // The search, the Mix and the next Track's media used up the rate
    // limit: the Listen waits for its turn.
    harness.advance(Duration::from_secs(10));

    let listen = only_listen(&harness);
    assert_eq!(listen["media"]["id"], TRACK_ID.to_string());
    assert_eq!(listen["lt"], 2);
    assert_eq!(listen["next_media"]["media"]["id"], AERODYNAMIC.to_string());
}

#[test]
fn time_spent_paused_is_not_counted_but_each_pause_is() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));
    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_secs(3));
    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_millis(1500));

    harness.press(KeyCode::Char('q'));

    let listen = only_listen(&harness);
    assert_eq!(listen["lt"], 2);
    assert_eq!(listen["stat"]["pause"], 1);
}

#[test]
fn each_seek_is_counted_and_only_the_time_heard_is() {
    let mut harness = Harness::launch();
    serve_media(
        &harness,
        &recorded_media_urls(),
        synthetic_media(TRACK_ID, 20),
    );
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));
    harness.press(KeyCode::Right);
    harness.advance(Duration::from_secs(1));
    harness.press(KeyCode::Right);
    harness.advance(Duration::from_secs(1));
    assert!(harness.screen().contains("0:13"), "{}", harness.screen());

    harness.press(KeyCode::Char('q'));

    let listen = only_listen(&harness);
    assert_eq!(listen["lt"], 3);
    assert_eq!(listen["stat"]["seek"], 2);
}

#[test]
fn changing_the_volume_is_not_a_seek() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));
    harness.press(KeyCode::Char('-'));
    harness.advance(Duration::from_secs(1));

    harness.press(KeyCode::Char('q'));

    let listen = only_listen(&harness);
    assert_eq!(listen["lt"], 2);
    assert_eq!(listen["stat"]["seek"], 0);
}

#[test]
fn closing_odn_reports_the_track_being_played() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(3));

    harness.press(KeyCode::Char('q'));

    let listen = only_listen(&harness);
    assert_eq!(listen["lt"], 3);
    assert!(listen.get("next_media").is_none(), "{listen}");
}

#[test]
fn a_track_that_never_started_playing_is_not_reported() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    accept_listens(&harness);
    harness
        .deezer()
        .hold(Upstream::Cdn, "GET", crate::playing::MEDIA_FILE);
    play_first_result(&mut harness);

    harness.press(KeyCode::Char('q'));

    assert!(listens(&harness).is_empty());
    harness
        .deezer()
        .release(Upstream::Cdn, "GET", crate::playing::MEDIA_FILE);
}

#[test]
fn a_report_deezer_refuses_does_not_interrupt_playback() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    // A refusal other than for a stale session, which would be retried.
    // Derived from the recorded stale-session one.
    harness.deezer().serve_body(
        Upstream::PrivateApi,
        "POST",
        LISTEN_CALL,
        br#"{"error": {"LISTEN_REFUSED": "Refused"}, "payload": null, "results": {}}"#.to_vec(),
    );
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    play_first_result_again(&mut harness);
    harness.advance(Duration::from_secs(2));

    assert_eq!(listens(&harness).len(), 1);
    let screen = harness.screen();
    assert!(screen.contains("0:02"), "{screen}");
    assert!(!screen.contains("Nothing is playing"), "{screen}");
    let heard = harness.audio().samples();
    assert!(!heard.is_empty());
    assert_eq!(heard[..], media.samples[..heard.len()]);
}

#[test]
fn a_report_that_cannot_reach_deezer_does_not_interrupt_playback() {
    // No answer is served for Listens: the server answers 404.
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(2));

    play_first_result_again(&mut harness);
    harness.advance(Duration::from_secs(2));

    assert_eq!(listens(&harness).len(), 1);
    let screen = harness.screen();
    assert!(screen.contains("0:02"), "{screen}");
    assert!(!screen.contains("Nothing is playing"), "{screen}");
}

#[test]
fn a_listen_beyond_the_rate_limit_waits_for_its_turn_instead_of_being_dropped() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    // Sign-in, the Favorites, the Track's media, its Mix and the media of
    // the Mix's first Track took 8 requests; the media of the Track
    // replacing it uses up the window, so neither Listen can go yet.
    harness.advance(Duration::from_secs(1));
    play_first_result_again(&mut harness);
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    assert!(listens(&harness).is_empty());

    harness.advance(Duration::from_secs(10));
    // Both Listens go out together once the window frees, so they may reach
    // Deezer in either order: each one carries when its Track started.
    let mut listens = listens(&harness);
    listens.sort_by_key(|listen| listen["ts_listen"].as_u64());
    let heard: Vec<_> = listens.iter().map(|listen| listen["lt"].clone()).collect();
    assert_eq!(heard, [1, 2], "{listens:?}");
}

#[test]
fn a_listen_refused_for_a_stale_session_is_reported_again_once_the_session_is_renewed() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    harness.deezer().serve(
        Upstream::PrivateApi,
        "POST",
        LISTEN_CALL,
        "private_api/gw_error_invalid_api_token.json",
    );
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", ACCOUNT_CALL);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));
    assert_eq!(listens(&harness).len(), 1);

    // The renewed session is accepted.
    accept_listens(&harness);
    harness
        .deezer()
        .release(Upstream::PrivateApi, "POST", ACCOUNT_CALL);
    harness.advance(Duration::from_secs(10));

    let account_checks = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .iter()
        .filter(|request| request.target == ACCOUNT_CALL)
        .count();
    assert_eq!(account_checks, 2);
    let listens = listens(&harness);
    assert_eq!(listens.len(), 2, "{listens:?}");
    assert_eq!(listens[1]["media"]["id"], TRACK_ID.to_string());
    assert_eq!(listens[1]["lt"], TRACK_SECONDS);
    assert_eq!(listens[1]["ts_listen"], listens[0]["ts_listen"]);
}

#[test]
fn a_mix_track_is_reported_with_the_recommendation_data_deezer_sent_with_it() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.press(KeyCode::Char('n'));
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    harness.advance(Duration::from_secs(10));

    let mix: Value = serde_json::from_slice(&read_fixture(RECORDED_MIX)).expect("a JSON fixture");
    let recorded_payload = mix["results"]["data"]
        .as_array()
        .expect("a list of Tracks")
        .iter()
        .find(|track| names_track(&track["SNG_ID"], AERODYNAMIC))
        .expect("Aerodynamic is in the recorded Mix")["__PAYLOAD__"]
        .clone();
    let listens = listens(&harness);
    assert_eq!(listens.len(), 2, "{listens:?}");
    // Sent together, so they may reach Deezer in either order.
    let listen_of = |track_id: u64| {
        listens
            .iter()
            .find(|listen| names_track(&listen["media"]["id"], track_id))
            .expect("a Listen of the Track")
    };
    assert_eq!(listen_of(TRACK_ID)["payload"], serde_json::json!({}));
    assert_eq!(listen_of(AERODYNAMIC)["payload"], recorded_payload);
}

#[test]
fn a_mix_track_is_reported_as_played_from_the_mix_of_its_seed() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    accept_listens(&harness);
    play_first_result(&mut harness);
    harness.press(KeyCode::Char('n'));
    harness.advance(Duration::from_secs(2));

    harness.press(KeyCode::Char('q'));
    harness.advance(Duration::from_secs(10));

    let listens = listens(&harness);
    let mix_listen = listens
        .iter()
        .find(|listen| names_track(&listen["media"]["id"], AERODYNAMIC))
        .expect("a Listen of the Mix Track");
    assert_eq!(mix_listen["ctxt"]["t"], "track_mix_contextual");
    assert_eq!(mix_listen["ctxt"]["id"], TRACK_ID.to_string());
}
