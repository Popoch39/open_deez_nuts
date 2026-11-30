//! The Deezer layer: the official public API and the private web API behind
//! one interface (ADR 0002).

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
