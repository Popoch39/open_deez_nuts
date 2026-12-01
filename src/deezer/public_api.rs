//! Deezer's official, unauthenticated API.

use std::future::Future;
use std::time::Duration;

use serde::Deserialize;

use super::{Album, CoverId, Error, Track};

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

    pub fn search_albums(
        &self,
        query: &str,
    ) -> impl Future<Output = Result<Vec<Album>, Error>> + Send + 'static {
        let request = self
            .http
            .get(format!("{}/search/album", self.base_url))
            .query(&[("q", query)]);
        async move {
            let response: ListResponse<AlbumSummaryRecord> =
                request.send().await?.error_for_status()?.json().await?;
            Ok(response
                .into_result()?
                .into_iter()
                .map(AlbumSummaryRecord::into_album)
                .collect())
        }
    }

    /// The Tracks of Album `album_id`, in the Album's order.
    pub fn album_tracks(
        &self,
        album_id: u64,
    ) -> impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static {
        let request = self.http.get(format!("{}/album/{album_id}", self.base_url));
        async move {
            let response: AlbumResponse = request.send().await?.error_for_status()?.json().await?;
            if let Some(error) = response.error {
                return Err(Error::Api {
                    code: error.code,
                    message: error.message,
                });
            }
            Ok(response
                .tracks
                .data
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

#[derive(Deserialize)]
struct AlbumSummaryRecord {
    id: u64,
    title: String,
    nb_tracks: u32,
    artist: ArtistRecord,
}

impl AlbumSummaryRecord {
    fn into_album(self) -> Album {
        Album {
            id: self.id,
            title: self.title,
            artist: self.artist.name,
            track_count: self.nb_tracks,
        }
    }
}

/// An Album with its Tracks, or the public API's `error` object.
#[derive(Deserialize)]
struct AlbumResponse {
    #[serde(default)]
    tracks: AlbumTracksRecord,
    error: Option<ApiError>,
}

#[derive(Deserialize, Default)]
struct AlbumTracksRecord {
    data: Vec<TrackRecord>,
}
