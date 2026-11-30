use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use odn::deezer::Endpoints;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;

/// Path prefixes under which the server stands in for each Deezer upstream.
const PUBLIC_API_PREFIX: &str = "/public-api";
const PRIVATE_API_PREFIX: &str = "/private-api";

/// A request as it reached the server, so tests can assert on what was sent
/// to Deezer (a Listen report, for instance).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRequest {
    pub method: String,
    /// Path and query, without the upstream prefix.
    pub target: String,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Upstream {
    PublicApi,
    PrivateApi,
}

impl Upstream {
    fn prefix(self) -> &'static str {
        match self {
            Self::PublicApi => PUBLIC_API_PREFIX,
            Self::PrivateApi => PRIVATE_API_PREFIX,
        }
    }
}

type Route = (Upstream, String, String);

#[derive(Default)]
struct State {
    routes: HashMap<Route, Vec<u8>>,
    requests: Vec<(Upstream, RecordedRequest)>,
}

/// A local HTTP server that replays recorded Deezer responses from
/// `tests/fixtures/deezer/` and records every request it receives.
/// Unknown routes answer 404, so nothing ever falls through to Deezer.
pub struct FixtureServer {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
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
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        runtime.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, shared.clone()));
            }
        });
        Self {
            address,
            state,
            _runtime: runtime,
        }
    }

    /// Endpoints that point the Deezer layer at this server.
    pub fn endpoints(&self) -> Endpoints {
        Endpoints {
            public_api: format!("http://{}{PUBLIC_API_PREFIX}", self.address),
            private_api: format!("http://{}{PRIVATE_API_PREFIX}", self.address),
        }
    }

    /// Answers `method target` on `upstream` with the JSON body recorded in
    /// `tests/fixtures/deezer/<fixture>`.
    pub fn serve(&self, upstream: Upstream, method: &str, target: &str, fixture: &str) {
        let path: PathBuf = [
            env!("CARGO_MANIFEST_DIR"),
            "tests",
            "fixtures",
            "deezer",
            fixture,
        ]
        .iter()
        .collect();
        let body = std::fs::read(&path)
            .unwrap_or_else(|error| panic!("cannot read fixture {}: {error}", path.display()));
        self.lock()
            .routes
            .insert((upstream, method.to_owned(), target.to_owned()), body);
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
        self.state.lock().expect("fixture server lock poisoned")
    }
}

async fn serve(stream: TcpStream, state: Arc<Mutex<State>>) {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await.is_err() {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let full_target = parts.next().unwrap_or_default().to_owned();

    let mut content_length = 0;
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header).await {
            Ok(0) | Err(_) => return,
            Ok(_) if header.trim().is_empty() => break,
            Ok(_) => {
                if let Some((name, value)) = header.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    content_length = value.trim().parse().unwrap_or(0);
                }
            }
        }
    }
    let mut body = vec![0; content_length];
    if reader.read_exact(&mut body).await.is_err() {
        return;
    }

    let response = route(&state, method, &full_target, body);
    let (status, body) = match response {
        Some(body) => ("200 OK", body),
        None => ("404 Not Found", b"{}".to_vec()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let mut stream = reader.into_inner();
    // A test that stopped listening is not this server's failure to report.
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(&body).await;
}

fn route(
    state: &Mutex<State>,
    method: String,
    full_target: &str,
    body: Vec<u8>,
) -> Option<Vec<u8>> {
    let (upstream, target) = [Upstream::PublicApi, Upstream::PrivateApi]
        .into_iter()
        .find_map(|upstream| {
            full_target
                .strip_prefix(upstream.prefix())
                .map(|target| (upstream, target.to_owned()))
        })?;
    let mut state = state.lock().expect("fixture server lock poisoned");
    let response = state
        .routes
        .get(&(upstream, method.clone(), target.clone()))
        .cloned();
    state.requests.push((
        upstream,
        RecordedRequest {
            method,
            target,
            body,
        },
    ));
    response
}
