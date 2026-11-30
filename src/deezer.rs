//! The Deezer layer: the official public API and the private web API behind
//! one interface (ADR 0002).

mod private_api;
mod public_api;
mod rate_limit;
mod stream_cipher;
mod stream_key;

use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::clock::Clock;
use rate_limit::RateLimiter;
pub use stream_cipher::decrypt_stream;
pub use stream_key::{KeyFingerprint, StreamKey};

/// Requests allowed to Deezer in any `RATE_LIMIT_WINDOW`.
const RATE_LIMIT_REQUESTS: usize = 10;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);

/// Base URLs of the two Deezer upstreams. Injected so that tests can point
/// them at a local server replaying recorded responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// Official, unauthenticated API: catalogue, search, Covers.
    pub public_api: String,
    /// Private web API: sign-in, Mix, media, Listen reporting.
    pub private_api: String,
}

impl Endpoints {
    pub fn production() -> Self {
        Self {
            public_api: "https://api.deezer.com".to_owned(),
            private_api: "https://www.deezer.com".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Duration,
}

#[derive(Debug)]
pub enum Error {
    /// Deezer could not be reached, or answered with an HTTP error.
    Http(reqwest::Error),
    /// Deezer answered with an error of its own in the response body.
    Api { code: u32, message: String },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(error) => write!(formatter, "Deezer is unreachable: {error}"),
            Self::Api { code, message } => {
                write!(formatter, "Deezer refused the request ({code}): {message}")
            }
        }
    }
}

impl std::error::Error for Error {}

/// The Listener's credential. It must never reach the screen, a log or an
/// error message, so it has no `Display` and its `Debug` is redacted.
pub struct Arl(String);

impl Arl {
    /// `None` unless `text` looks like an ARL. Deezer issues them as a long
    /// run of letters and digits, and anything else could not be sent as a
    /// cookie anyway.
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty()
            && text
                .chars()
                .all(|character| character.is_ascii_alphanumeric()))
        .then(|| Self(text.to_owned()))
    }

    /// The ARL itself, for the few places that must send or store it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Arl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Arl(<redacted>)")
    }
}

/// Why Deezer did not let the Listener in.
#[derive(Debug)]
pub enum SignInError {
    /// Deezer does not know the ARL: mistyped, expired or revoked.
    Rejected,
    /// The account is not on a paid offer, and free accounts are refused
    /// (ADR 0002).
    FreeAccount,
    /// The ARL could not be checked.
    Failed(Error),
}

/// The request was not sent, to stay within the client-side rate limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    /// How long until a request can be sent.
    pub retry_after: Duration,
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error)
    }
}

/// The one entry point to Deezer for the rest of the application.
pub struct Deezer {
    public_api: public_api::PublicApi,
    private_api: private_api::PrivateApi,
    clock: Arc<dyn Clock>,
    rate_limiter: Mutex<RateLimiter>,
}

impl Deezer {
    pub fn new(endpoints: Endpoints, clock: Arc<dyn Clock>) -> Self {
        Self {
            public_api: public_api::PublicApi::new(endpoints.public_api),
            private_api: private_api::PrivateApi::new(endpoints.private_api),
            clock,
            rate_limiter: Mutex::new(RateLimiter::new(RATE_LIMIT_REQUESTS, RATE_LIMIT_WINDOW)),
        }
    }

    /// Searches the catalogue for Tracks. The request is built now and sent
    /// when the returned future is polled, on whatever runtime runs it.
    pub fn search_tracks(
        &self,
        query: &str,
    ) -> Result<impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static, RateLimited> {
        self.take_request_slot()?;
        Ok(self.public_api.search_tracks(query))
    }

    /// Checks with Deezer that `arl` belongs to an account on a paid offer.
    pub fn sign_in(
        &self,
        arl: &Arl,
    ) -> Result<impl Future<Output = Result<(), SignInError>> + Send + 'static, RateLimited> {
        self.take_request_slot()?;
        Ok(self.private_api.check_account(arl))
    }

    fn take_request_slot(&self) -> Result<(), RateLimited> {
        self.rate_limiter
            .lock()
            .expect("rate limiter lock poisoned")
            .acquire(self.clock.now())
            .map_err(|retry_after| RateLimited { retry_after })
    }
}
