use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::support::{
    CHANNELS, Harness, Launch, SAMPLE_RATE, SESSION_COOKIE, SyntheticMedia, TEST_ARL, Upstream,
    WebPlayerKey, read_fixture, synthetic_media,
};

/// The first Track of `search_track.json`.
pub(crate) const TRACK_ID: u64 = 3135556;
pub(crate) const TRACK_SECONDS: usize = 5;

pub(crate) const LIST_DATA_CALL: &str =
    "/ajax/gw-light.php?method=song.getListData&input=3&api_version=1.0&api_token=FAKE_API_TOKEN";
pub(crate) const MEDIA_URL_CALL: &str = "/v1/get_url";
/// Where the recorded media URL points, on the CDN.
pub(crate) const MEDIA_FILE: &str = "/media/1/FAKE_PATH?FAKE_QUERY";
/// The host of the recorded media URL.
pub(crate) const RECORDED_CDN: &str = "https://cdnt-proxy.dzcdn.net";

pub(crate) const SEARCH_TITLE: &str = "\u{f002} Search";
/// What the elapsed part of the progress bar is drawn with.
const PROGRESS: char = '━';
/// Long enough for any search pause to be over.
pub(crate) const PAUSE: Duration = Duration::from_secs(1);

/// Serves everything a search for "daft punk" and playing its first Track
/// need, with `get_url` answered by `media_urls`.
fn serve_track_with(harness: &Harness, media_urls: &str) -> SyntheticMedia {
    serve_media(
        harness,
        media_urls,
        synthetic_media(TRACK_ID, TRACK_SECONDS),
    )
}

/// Same as [`serve_track_with`], with `media` on the CDN.
pub(crate) fn serve_media(
    harness: &Harness,
    media_urls: &str,
    media: SyntheticMedia,
) -> SyntheticMedia {
    let deezer = harness.deezer();
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=daft+punk",
        "public_api/search_track.json",
    );
    deezer.serve(
        Upstream::PrivateApi,
        "POST",
        LIST_DATA_CALL,
        "private_api/song_get_list_data.json",
    );
    deezer.serve_body(
        Upstream::Media,
        "POST",
        MEDIA_URL_CALL,
        media_urls
            .replace(RECORDED_CDN, &deezer.cdn_url())
            .into_bytes(),
    );
    deezer.serve_body(Upstream::Cdn, "GET", MEDIA_FILE, media.encrypted.clone());
    media
}

pub(crate) fn recorded_media_urls() -> String {
    String::from_utf8(read_fixture("media/get_url.json")).expect("UTF-8 fixture")
}

pub(crate) fn serve_track(harness: &Harness) -> SyntheticMedia {
    serve_track_with(harness, &recorded_media_urls())
}

/// Searches, then presses Enter on the first result.
pub(crate) fn play_first_result(harness: &mut Harness) {
    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);
    harness.press(KeyCode::Enter);
}

fn footer(harness: &Harness) -> String {
    harness
        .screen()
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned()
}

fn progress_cells(harness: &Harness) -> usize {
    harness
        .screen()
        .chars()
        .filter(|&character| character == PROGRESS)
        .count()
}

fn seconds_of_audio(samples: usize) -> f64 {
    samples as f64 / f64::from(SAMPLE_RATE) / CHANNELS as f64
}

#[test]
fn enter_on_a_track_closes_the_popup_and_the_track_is_heard() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(!screen.contains(SEARCH_TITLE), "{screen}");
    let heard = harness.audio().samples();
    assert!(!heard.is_empty());
    assert_eq!(heard[..], media.samples[..heard.len()]);
    let format = harness.audio().format().expect("the output was opened");
    assert_eq!(
        (format.sample_rate, usize::from(format.channels)),
        (SAMPLE_RATE, CHANNELS)
    );
}

#[test]
fn the_playback_screen_shows_the_track_its_artist_and_album_and_how_long_it_lasts() {
    let mut harness = Harness::launch();
    serve_track(&harness);

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(screen.contains("Daft Punk"), "{screen}");
    assert!(screen.contains("Discovery"), "{screen}");
    assert!(screen.contains("0:00"), "{screen}");
    assert!(screen.contains("0:05"), "{screen}");
    assert!(!screen.contains("Nothing is playing"), "{screen}");
}

#[test]
fn the_elapsed_time_and_the_progress_bar_follow_playback() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    play_first_result(&mut harness);
    let progress_at_start = progress_cells(&harness);

    harness.advance(Duration::from_secs(2));

    let screen = harness.screen();
    assert!(screen.contains("0:02"), "{screen}");
    assert!(progress_cells(&harness) > progress_at_start, "{screen}");
    let heard = harness.audio().samples();
    assert!(seconds_of_audio(heard.len()) >= 2.0);
    assert_eq!(heard[..], media.samples[..heard.len()]);
}

#[test]
fn the_requests_for_the_media_carry_the_session_and_the_track() {
    let mut harness = Harness::launch();
    serve_track(&harness);

    play_first_result(&mut harness);

    let track_data = harness
        .deezer()
        .requests(Upstream::PrivateApi)
        .into_iter()
        .find(|request| request.target == LIST_DATA_CALL)
        .expect("the Track's data was asked for");
    let cookie = track_data.header("cookie").expect("a cookie was sent");
    assert!(cookie.contains(&format!("arl={TEST_ARL}")), "{cookie}");
    assert!(cookie.contains(SESSION_COOKIE), "{cookie}");
    assert!(String::from_utf8_lossy(&track_data.body).contains(&TRACK_ID.to_string()));

    let media_urls = harness.deezer().requests(Upstream::Media);
    assert_eq!(media_urls.len(), 1);
    let body = String::from_utf8_lossy(&media_urls[0].body).into_owned();
    assert!(body.contains("FAKE_LICENSE_TOKEN"), "{body}");
    assert!(body.contains("FAKE_TRACK_TOKEN"), "{body}");
    assert!(body.contains("BF_CBC_STRIPE"), "{body}");
}

#[test]
fn one_key_pauses_and_resumes() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);
    harness.advance(Duration::from_secs(1));

    harness.press(KeyCode::Char(' '));
    let heard_when_paused = harness.audio().samples().len();
    harness.advance(Duration::from_secs(2));

    let screen = harness.screen();
    assert!(screen.contains("Paused"), "{screen}");
    assert!(screen.contains("0:01"), "{screen}");
    assert!(harness.audio().is_paused());
    assert_eq!(harness.audio().samples().len(), heard_when_paused);

    harness.press(KeyCode::Char(' '));
    harness.advance(Duration::from_secs(2));

    let screen = harness.screen();
    assert!(!screen.contains("Paused"), "{screen}");
    assert!(screen.contains("0:03"), "{screen}");
    assert!(!harness.audio().is_paused());
    assert!(harness.audio().samples().len() > heard_when_paused);
}

#[test]
fn a_loading_indicator_shows_until_the_media_has_arrived() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    harness.deezer().hold(Upstream::Cdn, "GET", MEDIA_FILE);

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Loading"), "{screen}");
    assert!(screen.contains("One More Time"), "{screen}");
    assert!(harness.audio().samples().is_empty());

    harness.deezer().release(Upstream::Cdn, "GET", MEDIA_FILE);
    harness.advance(Duration::from_millis(100));

    let screen = harness.screen();
    assert!(!screen.contains("Loading"), "{screen}");
    assert!(!harness.audio().samples().is_empty());
}

#[test]
fn playback_stops_when_the_track_ends() {
    let mut harness = Harness::launch();
    let media = serve_track(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    assert_eq!(harness.audio().samples(), media.samples);
    let screen = harness.screen();
    assert!(screen.contains("Nothing is playing"), "{screen}");
}

#[test]
fn the_footer_offers_to_play_from_the_results_and_to_pause_while_playing() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    assert!(!footer(&harness).contains("Space Pause"));

    for character in "daft punk".chars() {
        harness.press(KeyCode::Char(character));
    }
    harness.advance(PAUSE);
    let in_the_search = footer(&harness);
    assert!(in_the_search.contains("Enter Play"), "{in_the_search}");

    harness.press(KeyCode::Enter);
    let while_playing = footer(&harness);
    assert!(while_playing.contains("Space Pause"), "{while_playing}");
}

#[test]
fn closing_odn_stops_the_music() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);

    harness.press(KeyCode::Char('q'));

    assert!(harness.has_quit());
    assert!(harness.audio().is_stopped());
}

#[test]
fn nothing_is_written_to_disk_while_playing() {
    let mut harness = Harness::launch();
    serve_track(&harness);
    play_first_result(&mut harness);

    harness.advance(Duration::from_secs(TRACK_SECONDS as u64 + 1));

    // Besides the ARL, only the times of the searches sent.
    assert_eq!(
        harness.files_on_disk(),
        vec![harness.arl_path(), harness.searches_path()]
    );
}

#[test]
fn the_key_in_the_configuration_is_used_when_the_web_player_has_none() {
    let mut harness = Launch::signed_in()
        .web_player_key(WebPlayerKey::Missing)
        .config("decryption_key = \"odn-test-key-016\"\n")
        .start();
    let media = serve_track(&harness);

    play_first_result(&mut harness);

    let heard = harness.audio().samples();
    assert!(!heard.is_empty(), "{}", harness.screen());
    assert_eq!(heard[..], media.samples[..heard.len()]);
}

#[test]
fn the_key_in_the_configuration_is_used_when_the_web_player_key_has_changed() {
    let mut harness = Launch::signed_in()
        .web_player_key(WebPlayerKey::Changed)
        .config("decryption_key = \"odn-test-key-016\"\n")
        .start();
    serve_track(&harness);

    play_first_result(&mut harness);

    assert!(
        !harness.audio().samples().is_empty(),
        "{}",
        harness.screen()
    );
}

#[test]
fn without_a_key_playback_does_not_start_and_says_where_to_put_one() {
    let mut harness = Launch::signed_in()
        .web_player_key(WebPlayerKey::Missing)
        .size(200, 30)
        .start();
    serve_track(&harness);

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Deezer changed its web player"), "{screen}");
    assert!(screen.contains("decryption_key"), "{screen}");
    assert!(
        screen.contains(&harness.config_path().display().to_string()),
        "{screen}"
    );
    assert!(harness.audio().samples().is_empty());
    assert!(harness.deezer().requests(Upstream::Cdn).is_empty());
}

#[test]
fn a_key_in_the_configuration_is_checked_against_the_same_fingerprint() {
    let mut harness = Launch::signed_in()
        .web_player_key(WebPlayerKey::Changed)
        .config("decryption_key = \"not-the-test-key\"\n")
        .size(200, 30)
        .start();
    serve_track(&harness);

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("does not match"), "{screen}");
    assert!(harness.audio().samples().is_empty());
}

#[test]
fn a_media_response_odn_does_not_understand_says_deezer_changed_something() {
    let mut harness = Launch::signed_in().size(200, 30).start();
    serve_track_with(
        &harness,
        &recorded_media_urls().replace("BF_CBC_STRIPE", "AES_256_GCM"),
    );

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Deezer changed"), "{screen}");
    assert!(screen.contains("update"), "{screen}");
    assert!(harness.audio().samples().is_empty());
}

#[test]
fn a_track_deezer_refuses_to_serve_says_so() {
    let mut harness = Launch::signed_in().size(200, 30).start();
    serve_track_with(
        &harness,
        &String::from_utf8(read_fixture("media/get_url_error_invalid_track_token.json"))
            .expect("UTF-8 fixture"),
    );

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("cannot be played"), "{screen}");
    assert!(
        screen.contains("An error occurred while decoding track token."),
        "{screen}"
    );
}
