use std::process::Command;

use crate::playing::{MEDIA_URL_CALL, TRACK_ID, play_first_result, serve_media};
use crate::support::{
    Harness, Launch, MP3_SAMPLE_RATE, TempDir, Upstream, read_fixture, synthetic_media,
    synthetic_mp3,
};

/// Every format odn asks for, best first, as the media service names them.
const FORMATS: [&str; 3] = ["FLAC", "MP3_320", "MP3_128"];

fn media_urls(fixture: &str) -> String {
    String::from_utf8(read_fixture(fixture)).expect("UTF-8 fixture")
}

/// The formats the media URL request asked for, in the order it asked.
fn formats_asked_for(harness: &Harness) -> Vec<&'static str> {
    let requests = harness.deezer().requests(Upstream::Media);
    let request = requests
        .iter()
        .find(|request| request.target == MEDIA_URL_CALL)
        .expect("the media URL was asked for");
    let body = String::from_utf8_lossy(&request.body);
    let mut asked: Vec<(usize, &str)> = FORMATS
        .into_iter()
        .filter_map(|format| {
            body.find(&format!("\"format\":\"{format}\""))
                .map(|position| (position, format))
        })
        .collect();
    asked.sort_unstable();
    asked.into_iter().map(|(_, format)| format).collect()
}

#[test]
fn by_default_flac_then_mp3_320_then_mp3_128_is_asked_for() {
    let mut harness = Harness::launch();
    serve_media(
        &harness,
        &media_urls("media/get_url.json"),
        synthetic_media(TRACK_ID, 2),
    );

    play_first_result(&mut harness);

    assert_eq!(formats_asked_for(&harness), FORMATS);
    assert!(!harness.audio().samples().is_empty());
}

#[test]
fn a_track_without_lossless_media_falls_back_to_mp3_320_and_plays() {
    let mut harness = Harness::launch();
    serve_media(
        &harness,
        &media_urls("media/get_url_mp3_320_derived.json"),
        synthetic_mp3(TRACK_ID, 2),
    );

    play_first_result(&mut harness);

    assert!(
        !harness.audio().samples().is_empty(),
        "{}",
        harness.screen()
    );
    let format = harness.audio().format().expect("the output was opened");
    assert_eq!(format.sample_rate, MP3_SAMPLE_RATE);
}

#[test]
fn a_track_with_only_mp3_128_media_still_plays() {
    let mut harness = Harness::launch();
    serve_media(
        &harness,
        &media_urls("media/get_url_mp3_128_derived.json"),
        synthetic_mp3(TRACK_ID, 2),
    );

    play_first_result(&mut harness);

    assert!(
        !harness.audio().samples().is_empty(),
        "{}",
        harness.screen()
    );
}

#[test]
fn a_cap_at_mp3_320_never_asks_for_flac() {
    let mut harness = Launch::signed_in()
        .config("max_quality = \"mp3_320\"\n")
        .start();
    serve_media(
        &harness,
        &media_urls("media/get_url_mp3_320_derived.json"),
        synthetic_mp3(TRACK_ID, 2),
    );

    play_first_result(&mut harness);

    assert_eq!(formats_asked_for(&harness), ["MP3_320", "MP3_128"]);
    assert!(!harness.audio().samples().is_empty());
}

#[test]
fn a_cap_at_mp3_128_asks_for_nothing_better() {
    let mut harness = Launch::signed_in()
        .config("max_quality = \"mp3_128\"\n")
        .start();
    serve_media(
        &harness,
        &media_urls("media/get_url_mp3_128_derived.json"),
        synthetic_mp3(TRACK_ID, 2),
    );

    play_first_result(&mut harness);

    assert_eq!(formats_asked_for(&harness), ["MP3_128"]);
    assert!(!harness.audio().samples().is_empty());
}

#[test]
fn media_above_the_cap_is_not_played_even_if_deezer_serves_it() {
    let mut harness = Launch::signed_in()
        .config("max_quality = \"mp3_320\"\n")
        .size(200, 30)
        .start();
    serve_media(
        &harness,
        &media_urls("media/get_url.json"),
        synthetic_media(TRACK_ID, 2),
    );

    play_first_result(&mut harness);

    let screen = harness.screen();
    assert!(screen.contains("Deezer changed"), "{screen}");
    assert!(harness.audio().samples().is_empty());
    assert!(harness.deezer().requests(Upstream::Cdn).is_empty());
}

#[test]
fn an_unknown_quality_in_the_configuration_is_refused_at_launch() {
    let config_home = TempDir::new();
    let config_dir = config_home.path().join("odn");
    std::fs::create_dir_all(&config_dir).expect("the configuration directory is created");
    std::fs::write(config_dir.join("config.toml"), "max_quality = \"hifi\"\n")
        .expect("the configuration is written");
    let data_home = TempDir::new();

    let output = Command::new(env!("CARGO_BIN_EXE_odn"))
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("XDG_DATA_HOME", data_home.path())
        .env_remove("ODN_ARL")
        .output()
        .expect("odn runs");

    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("max_quality"), "{stderr}");
    assert!(stderr.contains("mp3_320"), "{stderr}");
}
