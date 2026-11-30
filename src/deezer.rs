//! The Deezer layer: the official public API and the private web API behind
//! one interface (ADR 0002).

mod public_api;

use std::fmt;
use std::future::Future;
use std::time::Duration;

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

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error)
    }
}

/// The one entry point to Deezer for the rest of the application.
pub struct Deezer {
    public_api: public_api::PublicApi,
}

impl Deezer {
    pub fn new(endpoints: Endpoints) -> Self {
        Self {
            public_api: public_api::PublicApi::new(endpoints.public_api),
        }
    }

    /// Searches the catalogue for Tracks. The request is built now and sent
    /// when the returned future is polled, on whatever runtime runs it.
    pub fn search_tracks(
        &self,
        query: &str,
    ) -> impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static {
        self.public_api.search_tracks(query)
    }
}
