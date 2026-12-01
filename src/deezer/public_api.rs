//! Deezer's official, unauthenticated API.

use std::future::Future;
use std::time::Duration;

use serde::Deserialize;

use super::{CoverId, Error, Track};

pub struct PublicApi {
    http: reqwest::Client,
    base_url: String,
}

impl PublicApi {
    pub fn new(base_url: String) -> Self {
        Self {
            http: super::http_client(),
            base_url,
        }
    }

    pub fn search_tracks(
        &self,
        query: &str,
    ) -> impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static {
        let request = self
            .http
            .get(format!("{}/search/track", self.base_url))
            .query(&[("q", query)]);
        async move {
            let response: ListResponse<TrackRecord> =
                request.send().await?.error_for_status()?.json().await?;
            Ok(response
                .into_result()?
                .into_iter()
                .map(TrackRecord::into_track)
                .collect())
        }
    }
}

/// The public API answers errors with a 200 and an `error` object instead of
/// `data`.
#[derive(Deserialize)]
struct ListResponse<T> {
    #[serde(default = "Vec::new")]
    data: Vec<T>,
    error: Option<ApiError>,
}

impl<T> ListResponse<T> {
    fn into_result(self) -> Result<Vec<T>, Error> {
        match self.error {
            Some(error) => Err(Error::Api {
                code: error.code,
                message: error.message,
            }),
            None => Ok(self.data),
        }
    }
}

#[derive(Deserialize)]
struct ApiError {
    code: u32,
    message: String,
}

#[derive(Deserialize)]
struct TrackRecord {
    id: u64,
    title: String,
    /// In seconds.
    duration: u64,
    /// Whether Deezer can serve the Track to this Listener.
    readable: Option<bool>,
    artist: ArtistRecord,
    album: AlbumRecord,
}

#[derive(Deserialize)]
struct ArtistRecord {
    name: String,
}

#[derive(Deserialize)]
struct AlbumRecord {
    title: String,
    md5_image: Option<String>,
}

impl TrackRecord {
    fn into_track(self) -> Track {
        Track {
            id: self.id,
            title: self.title,
            artist: self.artist.name,
            album: self.album.title,
            duration: Duration::from_secs(self.duration),
            playable: self.readable.unwrap_or(true),
            cover: self.album.md5_image.as_deref().and_then(CoverId::new),
        }
    }
}
