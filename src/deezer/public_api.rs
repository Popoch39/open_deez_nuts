//! Deezer's official, unauthenticated API.

use std::future::Future;
use std::time::Duration;

use serde::Deserialize;

use super::{Album, AlbumId, Artist, ArtistId, CoverId, Error, Track, TrackId};

/// How many Top Tracks an Artist is shown with, and plays when started.
const TOP_TRACKS: u32 = 10;

pub struct PublicApi {
    http: reqwest::Client,
    base_url: String,
}

impl PublicApi {
    pub fn new(base_url: String, http: reqwest::Client) -> Self {
        Self { http, base_url }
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

    pub fn search_artists(
        &self,
        query: &str,
    ) -> impl Future<Output = Result<Vec<Artist>, Error>> + Send + 'static {
        let request = self
            .http
            .get(format!("{}/search/artist", self.base_url))
            .query(&[("q", query)]);
        async move {
            let response: ListResponse<ArtistSummaryRecord> =
                request.send().await?.error_for_status()?.json().await?;
            Ok(response
                .into_result()?
                .into_iter()
                .map(ArtistSummaryRecord::into_artist)
                .collect())
        }
    }

    /// The Top Tracks of Artist `artist_id`, most popular first.
    pub fn top_tracks(
        &self,
        artist_id: ArtistId,
    ) -> impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static {
        let request = self
            .http
            .get(format!("{}/artist/{artist_id}/top", self.base_url))
            .query(&[("limit", TOP_TRACKS)]);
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

    /// The Albums of `artist`, newest first. They are listed without their
    /// Artist, which the caller knows.
    pub fn artist_albums(
        &self,
        artist: &Artist,
    ) -> impl Future<Output = Result<Vec<Album>, Error>> + Send + 'static {
        let request = self
            .http
            .get(format!("{}/artist/{}/albums", self.base_url, artist.id));
        let artist_name = artist.name.clone();
        async move {
            let response: ListResponse<ArtistAlbumRecord> =
                request.send().await?.error_for_status()?.json().await?;
            Ok(response
                .into_result()?
                .into_iter()
                .map(|record| record.into_album(&artist_name))
                .collect())
        }
    }

    /// The Tracks of Album `album_id`, in the Album's order.
    pub fn album_tracks(
        &self,
        album_id: AlbumId,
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
            id: TrackId(self.id),
            title: self.title,
            artist: self.artist.name,
            album: self.album.title,
            duration: Duration::from_secs(self.duration),
            playable: self.readable.unwrap_or(true),
            cover: self.album.md5_image.as_deref().and_then(CoverId::new),
            mix_payload: None,
        }
    }
}

#[derive(Deserialize)]
struct AlbumSummaryRecord {
    id: u64,
    title: String,
    nb_tracks: u32,
    artist: ArtistRecord,
    md5_image: Option<String>,
}

impl AlbumSummaryRecord {
    fn into_album(self) -> Album {
        Album {
            id: AlbumId(self.id),
            title: self.title,
            artist: self.artist.name,
            track_count: Some(self.nb_tracks),
            year: None,
            cover: self.md5_image.as_deref().and_then(CoverId::new),
        }
    }
}

#[derive(Deserialize)]
struct ArtistSummaryRecord {
    id: u64,
    name: String,
    nb_album: u32,
    /// The URL of the picture: the public API does not name it on its own.
    picture_big: Option<String>,
}

impl ArtistSummaryRecord {
    fn into_artist(self) -> Artist {
        Artist {
            id: ArtistId(self.id),
            name: self.name,
            album_count: self.nb_album,
            picture: self.picture_big.as_deref().and_then(artist_picture),
        }
    }
}

/// An Album as listed for its Artist: without the Artist or its Track count.
#[derive(Deserialize)]
struct ArtistAlbumRecord {
    id: u64,
    title: String,
    /// `YYYY-MM-DD`.
    release_date: Option<String>,
    md5_image: Option<String>,
}

impl ArtistAlbumRecord {
    fn into_album(self, artist: &str) -> Album {
        Album {
            id: AlbumId(self.id),
            title: self.title,
            artist: artist.to_owned(),
            track_count: None,
            year: self
                .release_date
                .and_then(|date| date.get(..4)?.parse().ok()),
            cover: self.md5_image.as_deref().and_then(CoverId::new),
        }
    }
}

/// The picture named in `url`, a CDN URL like
/// `.../images/artist/<name>/500x500-000000-80-0-0.jpg`. An Artist without
/// a picture has an empty name there.
fn artist_picture(url: &str) -> Option<CoverId> {
    let (_, after) = url.split_once("/images/artist/")?;
    let (name, _) = after.split_once('/')?;
    CoverId::of_artist(name)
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
