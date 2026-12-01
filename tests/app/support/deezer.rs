use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use odn::deezer::Endpoints;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::sync::watch;

/// Path prefixes under which the server stands in for each Deezer upstream.
const PUBLIC_API_PREFIX: &str = "/public-api";
const PRIVATE_API_PREFIX: &str = "/private-api";
const MEDIA_PREFIX: &str = "/media";
const CDN_PREFIX: &str = "/cdn";
const IMAGES_PREFIX: &str = "/images-cdn";

/// How long a release may take before the test gives up; only reached when
/// the server is broken.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

/// A request as it reached the server, so tests can assert on what was sent
/// to Deezer (a Listen report, for instance).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRequest {
    pub method: String,
    /// Path and query, without the upstream prefix.
    pub target: String,
    /// Names in lower case, in the order received.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl RecordedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(received, _)| received.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Upstream {
    PublicApi,
    PrivateApi,
    /// Deezer's media service, which turns track tokens into media URLs.
    Media,
    /// The CDN the media URLs point to.
    Cdn,
    /// The CDN Covers are served from.
    Images,
}

impl Upstream {
    fn prefix(self) -> &'static str {
        match self {
            Self::PublicApi => PUBLIC_API_PREFIX,
            Self::PrivateApi => PRIVATE_API_PREFIX,
            Self::Media => MEDIA_PREFIX,
            Self::Cdn => CDN_PREFIX,
            Self::Images => IMAGES_PREFIX,
        }
    }
}

type Route = (Upstream, String, String);

#[derive(Clone)]
struct Response {
    body: Vec<u8>,
    /// Sent on top of the content type and length.
    headers: Vec<(String, String)>,
}

#[derive(Default)]
struct State {
    routes: HashMap<Route, Response>,
    /// Answers given only to requests whose body contains the text, checked
    /// before `routes`: the private API and the media service take the
    /// Track a request is about in its body, not in its target.
    routes_by_body: Vec<(Route, String, Response)>,
    requests: Vec<(Upstream, RecordedRequest)>,
    /// Routes whose responses wait until the test releases them.
    held_routes: HashSet<Route>,
    /// Held routes that send the head of the response and this many bytes
    /// of its body before waiting, as a CDN does while a download is under
    /// way.
    held_after: HashMap<Route, usize>,
    /// Routes whose next response is cut after this many bytes of its
    /// body, the connection closed, as when the network goes away
    /// mid-download.
    cut_after: HashMap<Route, usize>,
    /// Routes never answered, the connection left open, as when the network
    /// silently stops answering mid-request.
    stalled_routes: HashSet<Route>,
    /// The route of each request received on a held route and not answered
    /// yet.
    held_requests: Vec<Route>,
    /// Whether connections are closed unanswered, as when the network is
    /// down.
    offline: bool,
    /// Connections closed unanswered while offline.
    refused_connections: usize,
}

struct Shared {
    state: Mutex<State>,
    /// Signalled whenever a route is released.
    releases: watch::Sender<()>,
}

/// A local HTTP server that replays recorded Deezer responses from
/// `tests/fixtures/deezer/` and records every request it receives.
/// Unknown routes answer 404, so nothing ever falls through to Deezer.
pub struct FixtureServer {
    address: SocketAddr,
    shared: Arc<Shared>,
    // Owns the server task; dropping the harness stops the server.
    _runtime: Runtime,
}

impl FixtureServer {
    pub fn start() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_io()
            .build()
            .expect("fixture server runtime");
        let listener = runtime
            .block_on(TcpListener::bind("127.0.0.1:0"))
            .expect("fixture server bind");
        let address = listener.local_addr().expect("fixture server address");
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            releases: watch::Sender::new(()),
        });
        let server = shared.clone();
        runtime.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                if server.refuses_connection() {
                    drop(stream);
                } else {
                    tokio::spawn(serve(stream, server.clone()));
                }
            }
        });
        Self {
            address,
            shared,
            _runtime: runtime,
        }
    }

    /// Endpoints that point the Deezer layer at this server.
    pub fn endpoints(&self) -> Endpoints {
        Endpoints {
            public_api: format!("http://{}{PUBLIC_API_PREFIX}", self.address),
            private_api: format!("http://{}{PRIVATE_API_PREFIX}", self.address),
            media: format!("http://{}{MEDIA_PREFIX}", self.address),
            images: format!("http://{}{IMAGES_PREFIX}", self.address),
        }
    }

    /// Where the CDN stands, to point recorded media URLs at.
    pub fn cdn_url(&self) -> String {
        format!("http://{}{CDN_PREFIX}", self.address)
    }

    /// Answers `method target` on `upstream` with the JSON body recorded in
    /// `tests/fixtures/deezer/<fixture>`.
    pub fn serve(&self, upstream: Upstream, method: &str, target: &str, fixture: &str) {
        self.serve_body(upstream, method, target, read_fixture(fixture));
    }

    /// Like [`Self::serve`], and the response also sets `cookie`.
    pub fn serve_with_cookie(
        &self,
        upstream: Upstream,
        method: &str,
        target: &str,
        fixture: &str,
        cookie: &str,
    ) {
        self.insert_route(
            upstream,
            method,
            target,
            Response {
                body: read_fixture(fixture),
                headers: vec![("set-cookie".to_owned(), cookie.to_owned())],
            },
        );
    }

    /// Answers `method target` on `upstream` with `body` as it is.
    pub fn serve_body(&self, upstream: Upstream, method: &str, target: &str, body: Vec<u8>) {
        self.insert_route(
            upstream,
            method,
            target,
            Response {
                body,
                headers: Vec::new(),
            },
        );
    }

    /// Like [`Self::serve_body`], for requests whose body contains
    /// `needle` only. The latest answer given for a needle wins.
    pub fn serve_body_matching(
        &self,
        upstream: Upstream,
        method: &str,
        target: &str,
        needle: &str,
        body: Vec<u8>,
    ) {
        self.lock().routes_by_body.push((
            (upstream, method.to_owned(), target.to_owned()),
            needle.to_owned(),
            Response {
                body,
                headers: Vec::new(),
            },
        ));
    }

    fn insert_route(&self, upstream: Upstream, method: &str, target: &str, response: Response) {
        self.lock()
            .routes
            .insert((upstream, method.to_owned(), target.to_owned()), response);
    }

    /// Holds back the responses to `method target` on `upstream` until
    /// [`Self::release`], to deliver them after later ones.
    pub fn hold(&self, upstream: Upstream, method: &str, target: &str) {
        self.lock()
            .held_routes
            .insert((upstream, method.to_owned(), target.to_owned()));
    }

    /// Sends the responses held back on `method target`, and answers that
    /// route at once from now on. Returns once they are on their way, so
    /// that the harness then waits for the application to receive them.
    pub fn release(&self, upstream: Upstream, method: &str, target: &str) {
        let route = (upstream, method.to_owned(), target.to_owned());
        {
            let mut state = self.lock();
            state.held_routes.remove(&route);
            state.held_after.remove(&route);
        }
        self.shared.releases.send_replace(());
        let deadline = Instant::now() + RELEASE_TIMEOUT;
        while self.lock().held_requests.contains(&route) {
            assert!(Instant::now() < deadline, "held responses were not sent");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Like [`Self::hold`], but sends the first `bytes` of the body before
    /// holding back the rest.
    pub fn hold_after(&self, upstream: Upstream, method: &str, target: &str, bytes: usize) {
        let route = (upstream, method.to_owned(), target.to_owned());
        let mut state = self.lock();
        state.held_routes.insert(route.clone());
        state.held_after.insert(route, bytes);
    }

    /// Closes the connection of the next response to `method target` on
    /// `upstream` once the first `bytes` of its body are sent; later ones
    /// are whole.
    pub fn cut_after(&self, upstream: Upstream, method: &str, target: &str, bytes: usize) {
        self.lock()
            .cut_after
            .insert((upstream, method.to_owned(), target.to_owned()), bytes);
    }

    /// Never answers `method target` on `upstream`, leaving the connection
    /// open: only the client's own timeouts can end such a request.
    pub fn stall(&self, upstream: Upstream, method: &str, target: &str) {
        self.lock()
            .stalled_routes
            .insert((upstream, method.to_owned(), target.to_owned()));
    }

    /// Cuts the network: from now on every connection is closed before
    /// anything is answered, until [`Self::come_back_online`].
    pub fn go_offline(&self) {
        self.lock().offline = true;
    }

    pub fn come_back_online(&self) {
        self.lock().offline = false;
    }

    /// Connections closed unanswered while offline: one per attempt to
    /// reach Deezer.
    pub fn refused_connections(&self) -> usize {
        self.lock().refused_connections
    }

    /// Requests received and held back, not answered yet.
    pub fn held_requests(&self) -> usize {
        self.lock().held_requests.len()
    }

    /// Every request received by `upstream`, oldest first.
    pub fn requests(&self, upstream: Upstream) -> Vec<RecordedRequest> {
        self.lock()
            .requests
            .iter()
            .filter(|(received_by, _)| *received_by == upstream)
            .map(|(_, request)| request.clone())
            .collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.lock()
    }
}

/// The bytes of `tests/fixtures/deezer/<fixture>`.
pub fn read_fixture(fixture: &str) -> Vec<u8> {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "tests",
        "fixtures",
        "deezer",
        fixture,
    ]
    .iter()
    .collect();
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read fixture {}: {error}", path.display()))
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("fixture server lock poisoned")
    }

    /// Whether a new connection must be closed unanswered, counting it if
    /// so.
    fn refuses_connection(&self) -> bool {
        let mut state = self.lock();
        if state.offline {
            state.refused_connections += 1;
        }
        state.offline
    }
}

async fn serve(stream: TcpStream, shared: Arc<Shared>) {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await.is_err() {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let full_target = parts.next().unwrap_or_default().to_owned();

    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header).await {
            Ok(0) | Err(_) => return,
            Ok(_) if header.trim().is_empty() => break,
            Ok(_) => {
                if let Some((name, value)) = header.split_once(':') {
                    headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
                }
            }
        }
    }
    let content_length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; content_length];
    if reader.read_exact(&mut body).await.is_err() {
        return;
    }

    let range_start = range_start(&headers);
    let answer = route(&shared, method, &full_target, headers, body).await;
    // The network went down while the request waited for its answer.
    if shared.refuses_connection() {
        return;
    }
    let (status, Response { body, mut headers }, delivery) = match answer {
        Some((response, delivery)) => ("200 OK", response, delivery),
        None => (
            "404 Not Found",
            Response {
                body: b"{}".to_vec(),
                headers: Vec::new(),
            },
            Delivery::Whole,
        ),
    };
    // A download cut short is resumed from where it stopped, as the CDN
    // allows.
    let (status, body) = match range_start {
        Some(start) if status == "200 OK" && start <= body.len() => {
            headers.push((
                "content-range".to_owned(),
                format!(
                    "bytes {start}-{}/{}",
                    body.len().saturating_sub(1),
                    body.len()
                ),
            ));
            ("206 Partial Content", body[start..].to_vec())
        }
        _ => (status, body),
    };
    let extra_headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{extra_headers}connection: close\r\n\r\n",
        body.len()
    );
    let mut stream = reader.into_inner();
    // A test that stopped listening is not this server's failure to report.
    let _ = stream.write_all(head.as_bytes()).await;
    match delivery {
        Delivery::Whole => {
            let _ = stream.write_all(&body).await;
        }
        Delivery::HeldAfter { route, bytes } => {
            let (first, rest) = body.split_at(bytes.min(body.len()));
            let _ = stream.write_all(first).await;
            let _ = stream.flush().await;
            let releases = shared.releases.subscribe();
            shared.lock().held_requests.push(route.clone());
            wait_for_release(&shared, &route, releases).await;
            let _ = stream.write_all(rest).await;
        }
        // Dropping the stream closes the connection short of the length
        // announced.
        Delivery::CutAfter(bytes) => {
            let _ = stream.write_all(&body[..bytes.min(body.len())]).await;
        }
    }
}

/// How the body of an answer is sent.
enum Delivery {
    Whole,
    /// The first `bytes`, then the rest once `route` is released.
    HeldAfter {
        route: Route,
        bytes: usize,
    },
    /// The first bytes, then the connection is closed.
    CutAfter(usize),
}

/// Where the `Range` header of a request asks the body to start, if it
/// asks for the rest of it from there.
fn range_start(headers: &[(String, String)]) -> Option<usize> {
    let (_, value) = headers.iter().find(|(name, _)| name == "range")?;
    value
        .strip_prefix("bytes=")?
        .strip_suffix('-')?
        .parse()
        .ok()
}

/// Waits until `route` is no longer held, then stops counting the request
/// among the held ones.
async fn wait_for_release(shared: &Shared, route: &Route, mut releases: watch::Receiver<()>) {
    while shared.lock().held_routes.contains(route) {
        if releases.changed().await.is_err() {
            break;
        }
    }
    let mut state = shared.lock();
    if let Some(index) = state.held_requests.iter().position(|held| held == route) {
        state.held_requests.swap_remove(index);
    }
}

async fn route(
    shared: &Shared,
    method: String,
    full_target: &str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) -> Option<(Response, Delivery)> {
    let (upstream, target) = [
        Upstream::PublicApi,
        Upstream::PrivateApi,
        Upstream::Media,
        Upstream::Cdn,
        Upstream::Images,
    ]
    .into_iter()
    .find_map(|upstream| {
        full_target
            .strip_prefix(upstream.prefix())
            .map(|target| (upstream, target.to_owned()))
    })?;
    let route = (upstream, method.clone(), target.clone());
    // Subscribed before checking, so a release in between is not missed.
    let releases = shared.releases.subscribe();
    let matching = |state: &State| {
        state
            .routes_by_body
            .iter()
            .rev()
            .find(|(by_body, needle, _)| {
                *by_body == route && String::from_utf8_lossy(&body).contains(needle.as_str())
            })
            .map(|(_, _, response)| response.clone())
    };
    let (held, stalled, delivery) = {
        let mut state = shared.lock();
        state.requests.push((
            upstream,
            RecordedRequest {
                method,
                target,
                headers,
                body: body.clone(),
            },
        ));
        let held_after = state
            .held_after
            .get(&route)
            .copied()
            .filter(|_| state.held_routes.contains(&route));
        let held = state.held_routes.contains(&route) && held_after.is_none();
        if held {
            state.held_requests.push(route.clone());
        }
        let delivery = match (held_after, state.cut_after.remove(&route)) {
            (Some(bytes), _) => Delivery::HeldAfter {
                route: route.clone(),
                bytes,
            },
            (None, Some(bytes)) => Delivery::CutAfter(bytes),
            (None, None) => Delivery::Whole,
        };
        (held, state.stalled_routes.contains(&route), delivery)
    };
    if stalled {
        std::future::pending::<()>().await;
    }
    if held {
        wait_for_release(shared, &route, releases).await;
    }
    let state = shared.lock();
    matching(&state)
        .or_else(|| state.routes.get(&route).cloned())
        .map(|response| (response, delivery))
}
