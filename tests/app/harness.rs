//! The harness's own guarantees that the feature tests rely on.

use crate::support::{Harness, MemorySink, RecordedRequest, Upstream};
use odn::player::AudioSink;

fn get(url: &str) -> (u16, String) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("client runtime")
        .block_on(async {
            let response = reqwest::get(url).await.expect("request reaches the server");
            let status = response.status().as_u16();
            (status, response.text().await.expect("response body"))
        })
}

#[test]
fn the_deezer_fixture_server_replays_recorded_responses_and_records_requests() {
    let harness = Harness::launch();
    let deezer = harness.deezer();
    deezer.serve(
        Upstream::PublicApi,
        "GET",
        "/search/track?q=daft%20punk",
        "public_api/search_track.json",
    );

    let (status, body) = get(&format!(
        "{}/search/track?q=daft%20punk",
        deezer.endpoints().public_api
    ));

    assert_eq!(status, 200);
    assert!(body.contains("One More Time"), "{body}");
    assert_eq!(
        deezer.requests(Upstream::PublicApi),
        vec![RecordedRequest {
            method: "GET".to_owned(),
            target: "/search/track?q=daft%20punk".to_owned(),
            body: Vec::new(),
        }]
    );
    assert!(deezer.requests(Upstream::PrivateApi).is_empty());
}

#[test]
fn the_deezer_fixture_server_answers_unknown_routes_with_not_found() {
    let harness = Harness::launch();

    let (status, _) = get(&format!(
        "{}/user/me",
        harness.deezer().endpoints().private_api
    ));

    assert_eq!(status, 404);
    assert_eq!(harness.deezer().requests(Upstream::PrivateApi).len(), 1);
}

#[test]
fn the_memory_sink_captures_what_the_player_outputs() {
    let sink = MemorySink::new();
    let mut output = sink.clone();

    output.play(&[0.25, -0.25]);
    output.play(&[0.5]);

    assert_eq!(sink.samples(), vec![0.25, -0.25, 0.5]);
    assert!(!sink.is_stopped());
}
