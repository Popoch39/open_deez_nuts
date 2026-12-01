//! The Mix: what plays once the Track the Listener started is over.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::playing::{
    LIST_DATA_CALL, MEDIA_URL_CALL, RECORDED_CDN, TRACK_ID, TRACK_SECONDS, play_first_result,
    recorded_media_urls, serve_track,
};
use crate::support::{Harness, SyntheticMedia, TEST_ARL, Upstream, read_fixture, synthetic_media};

pub(crate) const MIX_CALL: &str = "/ajax/gw-light.php?method=song.getSearchTrackMix&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";
pub(crate) const RECORDED_MIX: &str = "private_api/song_get_search_track_mix.json";

/// The recorded Mix seeded by [`TRACK_ID`]: the seed itself, then these two.
pub(crate) const AERODYNAMIC: u64 = 3135554;
pub(crate) const AROUND_THE_WORLD: u64 = 3167843;
/// Tracks of a later answer to the Mix call, derived from the recorded one.
pub(crate) const DIGITAL_LOVE: u64 = 3135560;
const SOMETHING_ABOUT_US: u64 = 3135561;

/// Long enough for a test to skip through Mix Tracks before they end.
const MIX_TRACK_SECONDS: usize = 30;
/// Long enough for every request held back by the rate limit to be sent.
pub(crate) const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);

/// Serves the media of Track `track_id` under a track token and a CDN path
/// of its own, so that each Track decodes to its own samples.
pub(crate) fn serve_media_of(harness: &Harness, track_id: u64) -> SyntheticMedia {
    let deezer = harness.deezer();
    let track_token = format!("FAKE_TRACK_TOKEN_{track_id}");
    let list_data = String::from_utf8(read_fixture("private_api/song_get_list_data.json"))
        .expect("UTF-8 fixture")
        .replace("FAKE_TRACK_TOKEN", &track_token);
    deezer.serve_body_matching(
        Upstream::PrivateApi,
        "POST",
        LIST_DATA_CALL,
        &format!("[{track_id}]"),
        list_data.into_bytes(),
    );
    let media_path = format!("FAKE_PATH_{track_id}");
    let media_urls = recorded_media_urls()
        .replace(RECORDED_CDN, &deezer.cdn_url())
        .replace("FAKE_PATH", &media_path);
    deezer.serve_body_matching(
        Upstream::Media,
        "POST",
        MEDIA_URL_CALL,
        &track_token,
        media_urls.into_bytes(),
    );
    let media = synthetic_media(track_id, MIX_TRACK_SECONDS);
    deezer.serve_body(
        Upstream::Cdn,
        "GET",
        &media_file_of(track_id),
        media.encrypted.clone(),
    );
    media
}

pub(crate) fn media_file_of(track_id: u64) -> String {
    format!("/media/1/FAKE_PATH_{track_id}?FAKE_QUERY")
}

/// The Track started from the search results, the recorded Mix it seeds,
/// and the media of that Mix's first Track.
pub(crate) fn serve_track_and_mix(harness: &Harness) -> SyntheticMedia {
    serve_track(harness);
    harness
        .deezer()
        .serve(Upstream::PrivateApi, "POST", MIX_CALL, RECORDED_MIX);
    serve_media_of(harness, AERODYNAMIC)
}

/// A later answer to the Mix call: the recorded one with its two last
/// Tracks replaced by others.
pub(crate) fn serve_refill(harness: &Harness) {
    let refill = String::from_utf8(read_fixture(RECORDED_MIX))
        .expect("UTF-8 fixture")
        .replace(&AERODYNAMIC.to_string(), &DIGITAL_LOVE.to_string())
        .replace("Aerodynamic", "Digital Love")
        .replace(
            &AROUND_THE_WORLD.to_string(),
            &SOMETHING_ABOUT_US.to_string(),
        )
        .replace(
            "Around the World / Harder, Better, Faster, Stronger",
            "Something About Us",
        );
    harness
        .deezer()
        .serve_body(Upstream::PrivateApi, "POST", MIX_CALL, refill.into_bytes());
}

fn mix_requests(harness: &Harness) -> Vec<String> {
    harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .filter(|request| request.target == MIX_CALL)
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect()
}

pub(crate) fn downloads_of(harness: &Harness, track_id: u64) -> usize {
    let media_file = media_file_of(track_id);
    harness
        .deezer()
        .requests(Upstream::Cdn)
        .iter()
        .filter(|request| request.target == media_file)
        .count()
}

/// The line under the progress bar that names the next Track.
pub(crate) fn next_line(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .find(|line| line.contains("Next"))
        .unwrap_or_default()
        .to_owned()
}

pub(crate) fn starts_with_samples_of(heard: &[f32], media: &SyntheticMedia) -> bool {
    !heard.is_empty() && heard[..] == media.samples[..heard.len()]
}

#[test]
fn when_a_track_from_the_search_results_ends_a_mix_seeded_by_it_plays() {
    let mut harness = Harness::launch();
    let aerodynamic = serve_track_and_mix(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(!screen.contains("Nothing is playing"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
}

#[test]
fn the_mix_is_asked_for_with_the_session_and_seeded_by_the_track_started() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);

    play_first_result(&mut harness);

    let mix_call = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .find(|request| request.target == MIX_CALL)
        .expect("the Mix was asked for");
    let cookie = mix_call.header("cookie").expect("a cookie was sent");
    assert!(cookie.contains(&format!("arl={TEST_ARL}")), "{cookie}");
    let body = String::from_utf8_lossy(&mix_call.body);
    assert!(
        body.contains(&format!("\"sng_id\":\"{TRACK_ID}\"")),
        "{body}"
    );
}

#[test]
fn a_line_shows_the_next_track() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);

    play_first_result(&mut harness);

    let next = next_line(&harness);
    assert!(next.contains("Aerodynamic"), "{}", harness.screen());
    assert!(next.contains("Daft Punk"), "{next}");
}

#[test]
fn a_key_skips_to_the_next_track() {
    let mut harness = Harness::launch();
    let aerodynamic = serve_track_and_mix(&harness);
    play_first_result(&mut harness);
    assert!(harness.screen().contains("One More Time"));

    harness.press(KeyCode::Char('n'));

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(!screen.contains("One More Time"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
    assert!(next_line(&harness).contains("Around the World"), "{screen}");
}

#[test]
fn the_footer_offers_to_skip_once_there_is_a_next_track() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);

    play_first_result(&mut harness);

    let footer = harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned();
    assert!(footer.contains("n Next"), "{footer}");
}

#[test]
fn the_next_track_is_loaded_before_the_current_one_ends_and_starts_without_a_wait() {
    let mut harness = Harness::launch();
    let aerodynamic = serve_track_and_mix(&harness);
    play_first_result(&mut harness);
    assert_eq!(downloads_of(&harness, AERODYNAMIC), 1);
    // Any further download of it would now hang and show as loading.
    harness
        .deezer()
        .hold(Upstream::Cdn, "GET", &media_file_of(AERODYNAMIC));

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    let screen = harness.screen();
    assert!(screen.contains("Aerodynamic"), "{screen}");
    assert!(screen.contains("Playing"), "{screen}");
    assert!(!screen.contains("Loading"), "{screen}");
    assert_eq!(downloads_of(&harness, AERODYNAMIC), 1);
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &aerodynamic
    ));
    // Besides the ARL, only the times of the searches sent.
    assert_eq!(
        harness.files_on_disk(),
        vec![harness.arl_path(), harness.searches_path()]
    );
}

#[test]
fn the_mix_extends_itself_before_it_runs_out() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_media_of(&harness, AROUND_THE_WORLD);
    let digital_love = serve_media_of(&harness, DIGITAL_LOVE);
    play_first_result(&mut harness);
    assert_eq!(mix_requests(&harness).len(), 1);
    serve_refill(&harness);

    // Around the World, the last Track of the Mix, is now the next one.
    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);

    let requests = mix_requests(&harness);
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests[1].contains(&format!("\"sng_id\":\"{AERODYNAMIC}\"")),
        "{}",
        requests[1]
    );

    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);
    let next = next_line(&harness);
    assert!(next.contains("Digital Love"), "{}", harness.screen());

    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);
    let screen = harness.screen();
    assert!(screen.contains("Digital Love"), "{screen}");
    assert!(starts_with_samples_of(
        &harness.audio().samples(),
        &digital_love
    ));
    assert!(
        next_line(&harness).contains("Something About Us"),
        "{screen}"
    );
}

#[test]
fn tracks_already_in_the_mix_are_not_added_again() {
    let mut harness = Harness::launch();
    serve_track_and_mix(&harness);
    serve_media_of(&harness, AROUND_THE_WORLD);
    play_first_result(&mut harness);

    // The same answer again: every Track in it has already been queued.
    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);
    harness.press(KeyCode::Char('n'));
    harness.advance(RATE_LIMIT_WINDOW);

    let screen = harness.screen();
    assert!(screen.contains("Around the World"), "{screen}");
    assert!(!next_line(&harness).contains("Harder"), "{screen}");
}
