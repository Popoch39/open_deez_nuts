//! ARL expiry: Deezer stops accepting the Listener's ARL in the middle of a
//! session.
//!
//! Deezer's answers to an expired ARL were not observed when the private API
//! was recorded. What is assumed here: once the ARL expires, the gateway
//! refuses the session's API token (`VALID_TOKEN_REQUIRED`, as recorded for a
//! stale token), and the account call answers as for an unknown ARL (user id
//! 0, as recorded for a rejected one).

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::mix::{AERODYNAMIC, serve_media_of, serve_track_and_mix};
use crate::playing::{LIST_DATA_CALL, TRACK_ID, TRACK_SECONDS, play_first_result};
use crate::support::{
    ACCOUNT_CALL, Harness, PAID_ACCOUNT, REJECTED_ARL, SESSION_COOKIE, TEST_ARL, Upstream,
    read_fixture, synthetic_media,
};

/// The title of the sign-in screen's border.
const SIGN_IN_TITLE: &str = "Sign in to Deezer";

/// The ARL the Listener pastes once the first one has expired.
const FRESH_ARL: &str = "fedcba9876543210fedcba9876543210FRESHARL";

/// What the gateway answers a call made with a session it no longer accepts.
const STALE_SESSION: &str = "private_api/gw_error_invalid_api_token.json";

/// Long enough for every request held back by the rate limit to be sent.
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);

/// Long enough for the Track started from the search results to end.
const PAST_THE_FIRST_TRACK: Duration = Duration::from_secs(TRACK_SECONDS as u64 + 1);

/// The gateway refuses the session when asked for the next Track's data,
/// which is fetched while the first Track plays.
fn refuse_session_for_next_track(harness: &Harness) {
    harness.deezer().serve_body_matching(
        Upstream::PrivateApi,
        "POST",
        LIST_DATA_CALL,
        &format!("[{AERODYNAMIC}]"),
        read_fixture(STALE_SESSION),
    );
}

fn serve_account(harness: &Harness, fixture: &str) {
    harness.deezer().serve_with_cookie(
        Upstream::PrivateApi,
        "POST",
        ACCOUNT_CALL,
        fixture,
        SESSION_COOKIE,
    );
}

/// Plays the first search result, with a Mix queued after it, while the
/// Listener's ARL expires.
fn expire_arl_while_playing(harness: &mut Harness) {
    serve_track_and_mix(harness);
    refuse_session_for_next_track(harness);
    serve_account(harness, REJECTED_ARL);
    play_first_result(harness);
}

/// The cookies sent with each account call, in order.
fn account_checks(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == ACCOUNT_CALL)
        .map(|request| request.header("cookie").unwrap_or_default().to_owned())
        .collect()
}

fn starts_with(heard: &[f32], samples: &[f32]) -> bool {
    !heard.is_empty() && heard.len() <= samples.len() && heard[..] == samples[..heard.len()]
}

#[test]
fn an_expired_arl_lets_the_current_track_finish_then_the_sign_in_screen_explains_why() {
    let mut harness = Harness::launch();
    expire_arl_while_playing(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(!screen.contains(SIGN_IN_TITLE), "{screen}");
    assert_eq!(
        account_checks(&harness),
        vec![format!("arl={TEST_ARL}"), format!("arl={TEST_ARL}")]
    );

    harness.advance(PAST_THE_FIRST_TRACK);

    assert_eq!(
        harness.audio().samples(),
        synthetic_media(TRACK_ID, TRACK_SECONDS).samples
    );
    let screen = harness.screen();
    assert!(screen.contains(SIGN_IN_TITLE), "{screen}");
    assert!(screen.contains("expired or was revoked"), "{screen}");
    assert!(!screen.contains("TESTARL"), "{screen}");
}

#[test]
fn signing_in_again_keeps_the_queue_and_plays_on_with_the_next_track() {
    let mut harness = Harness::launch();
    expire_arl_while_playing(&mut harness);
    harness.advance(PAST_THE_FIRST_TRACK);
    serve_account(&harness, PAID_ACCOUNT);
    let aerodynamic = serve_media_of(&harness, AERODYNAMIC);

    harness.paste(FRESH_ARL);
    harness.press(KeyCode::Enter);
    harness.advance(RATE_LIMIT_WINDOW);

    let screen = harness.screen();
    assert!(!screen.contains(SIGN_IN_TITLE), "{screen}");
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(starts_with(
        &harness.audio().samples(),
        &aerodynamic.samples
    ));
    let track_data = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .rev()
        .find(|request| request.target == LIST_DATA_CALL)
        .expect("the next Track's data was asked for");
    let cookie = track_data.header("cookie").unwrap_or_default();
    assert!(cookie.contains(&format!("arl={FRESH_ARL}")), "{cookie}");
}

#[test]
fn the_fresh_arl_replaces_the_stored_one() {
    let mut harness = Harness::launch();
    expire_arl_while_playing(&mut harness);
    harness.advance(PAST_THE_FIRST_TRACK);
    serve_account(&harness, PAID_ACCOUNT);

    harness.paste(FRESH_ARL);
    harness.press(KeyCode::Enter);
    // The search, the Track and its Mix used up the rate limit: the check
    // of the fresh ARL waits for its turn.
    harness.advance(RATE_LIMIT_WINDOW);

    assert_eq!(
        std::fs::read_to_string(harness.arl_path()).expect("stored ARL"),
        FRESH_ARL
    );
}

#[test]
fn a_stale_session_is_renewed_and_playback_carries_on_without_signing_in_again() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    refuse_session_for_next_track(&harness);
    harness
        .deezer()
        .hold(Upstream::PrivateApi, "POST", ACCOUNT_CALL);
    play_first_result(&mut harness);
    // The renewed session is accepted.
    let aerodynamic = serve_media_of(&harness, AERODYNAMIC);
    harness
        .deezer()
        .release(Upstream::PrivateApi, "POST", ACCOUNT_CALL);

    harness.advance(PAST_THE_FIRST_TRACK);
    harness.advance(RATE_LIMIT_WINDOW);

    let screen = harness.screen();
    assert!(!screen.contains(SIGN_IN_TITLE), "{screen}");
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(starts_with(
        &harness.audio().samples(),
        &aerodynamic.samples
    ));
    assert_eq!(account_checks(&harness).len(), 2);
}

#[test]
fn an_account_check_that_fails_is_not_taken_for_an_expired_arl() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    refuse_session_for_next_track(&harness);
    harness.deezer().serve_body(
        Upstream::PrivateApi,
        "POST",
        ACCOUNT_CALL,
        b"<html>502 Bad Gateway</html>".to_vec(),
    );
    play_first_result(&mut harness);
    harness.advance(PAST_THE_FIRST_TRACK);

    let screen = harness.screen();
    assert!(!screen.contains(SIGN_IN_TITLE), "{screen}");

    serve_account(&harness, PAID_ACCOUNT);
    let aerodynamic = serve_media_of(&harness, AERODYNAMIC);
    harness.advance(RATE_LIMIT_WINDOW);

    let screen = harness.screen();
    assert!(!screen.contains(SIGN_IN_TITLE), "{screen}");
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(starts_with(
        &harness.audio().samples(),
        &aerodynamic.samples
    ));
}
