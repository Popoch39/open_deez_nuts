//! Deezer's media service and CDN: from a track token to the encrypted
//! media, held in memory only (ADR 0001).

use std::future::Future;

use serde::{Deserialize, Serialize};

use super::{Error, LoadError};

/// The only cipher this player can decrypt.
const CIPHER: &str = "BF_CBC_STRIPE";
/// One quality for now: lossless, which paying accounts are offered.
const FORMAT: &str = "FLAC";

#[derive(Clone)]
pub struct MediaService {
    http: reqwest::Client,
    base_url: String,
}

impl MediaService {
    pub fn new(base_url: String) -> Self {
        Self {
            http: super::http_client(),
            base_url,
        }
    }

    /// Where to download the media of the Track `track_token` stands for.
    pub fn media_url(
        &self,
        license_token: &str,
        track_token: &str,
    ) -> impl Future<Output = Result<String, LoadError>> + Send + 'static {
        let request = self
            .http
            .post(format!("{}/v1/get_url", self.base_url))
            .json(&MediaRequest {
                license_token,
                media: [MediaChoice {
                    kind: "FULL",
                    formats: [FormatChoice {
                        cipher: CIPHER,
                        format: FORMAT,
                    }],
                }],
                track_tokens: [track_token],
            });
        async move {
            let response: MediaResponse = request.send().await?.error_for_status()?.json().await?;
            let track = response.data.into_iter().next().ok_or_else(|| {
                LoadError::Changed("the media service answered for no Track".to_owned())
            })?;
            if let Some(error) = track.errors.into_iter().next() {
                return Err(LoadError::Unavailable(error.message));
            }
            let media = track.media.into_iter().next().ok_or_else(|| {
                LoadError::Unavailable(format!("Deezer has no {FORMAT} media for this Track."))
            })?;
            if media.cipher.kind != CIPHER {
                return Err(LoadError::Changed(format!(
                    "the media is encrypted with {}, not {CIPHER}",
                    media.cipher.kind
                )));
            }
            media
                .sources
                .into_iter()
                .next()
                .map(|source| source.url)
                .ok_or_else(|| LoadError::Changed("the media has no source".to_owned()))
        }
    }

    /// The whole encrypted media, in memory.
    pub fn download(
        &self,
        url: &str,
    ) -> impl Future<Output = Result<Vec<u8>, LoadError>> + Send + 'static {
        let request = self.http.get(url);
        async move {
            let response = request.send().await?.error_for_status()?;
            // Reading raw bytes decodes nothing, so a failure here is the
            // connection dropping mid-download, not a response odn does not
            // understand.
            let media = response
                .bytes()
                .await
                .map_err(|error| LoadError::Failed(Error::Unreachable(error)))?;
            Ok(media.to_vec())
        }
    }
}

#[derive(Serialize)]
struct MediaRequest<'a> {
    license_token: &'a str,
    media: [MediaChoice; 1],
    track_tokens: [&'a str; 1],
}

#[derive(Serialize)]
struct MediaChoice {
    #[serde(rename = "type")]
    kind: &'static str,
    formats: [FormatChoice; 1],
}

#[derive(Serialize)]
struct FormatChoice {
    cipher: &'static str,
    format: &'static str,
}

#[derive(Deserialize)]
struct MediaResponse {
    data: Vec<TrackMedia>,
}

/// Either the media or the reasons there is none.
#[derive(Deserialize)]
struct TrackMedia {
    #[serde(default)]
    media: Vec<MediaRecord>,
    #[serde(default)]
    errors: Vec<MediaError>,
}

#[derive(Deserialize)]
struct MediaRecord {
    cipher: CipherRecord,
    sources: Vec<SourceRecord>,
}

#[derive(Deserialize)]
struct CipherRecord {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct SourceRecord {
    url: String,
}

#[derive(Deserialize)]
struct MediaError {
    message: String,
}
