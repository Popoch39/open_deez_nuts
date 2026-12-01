//! Deezer's media service and CDN: from a track token to the encrypted
//! media, held in memory only (ADR 0001).

use std::future::Future;

use serde::{Deserialize, Serialize};

use super::{Error, LoadError};

/// The only cipher this player can decrypt.
const CIPHER: &str = "BF_CBC_STRIPE";

/// A format the media service serves Tracks in, ordered best first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    #[default]
    Flac,
    Mp3_320,
    Mp3_128,
}

impl Quality {
    const BEST_FIRST: [Self; 3] = [Self::Flac, Self::Mp3_320, Self::Mp3_128];

    /// Every quality no better than `self`, best first.
    fn and_below(self) -> impl Iterator<Item = Self> {
        Self::BEST_FIRST
            .into_iter()
            .filter(move |quality| *quality >= self)
    }

    /// What the media service calls it.
    pub(super) fn format(self) -> &'static str {
        match self {
            Self::Flac => "FLAC",
            Self::Mp3_320 => "MP3_320",
            Self::Mp3_128 => "MP3_128",
        }
    }
}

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

    /// Where to download the media of the Track `track_token` stands for,
    /// in the best format the account and the Track allow up to
    /// `max_quality`. The media service picks among the formats asked for.
    pub fn media_url(
        &self,
        license_token: &str,
        track_token: &str,
        max_quality: Quality,
    ) -> impl Future<Output = Result<(String, Quality), LoadError>> + Send + 'static {
        let formats: Vec<&'static str> = max_quality.and_below().map(Quality::format).collect();
        let request = self
            .http
            .post(format!("{}/v1/get_url", self.base_url))
            .json(&MediaRequest {
                license_token,
                media: [MediaChoice {
                    kind: "FULL",
                    formats: formats
                        .iter()
                        .map(|&format| FormatChoice {
                            cipher: CIPHER,
                            format,
                        })
                        .collect(),
                }],
                track_tokens: [track_token],
            });
        async move {
            let response: MediaResponse = request.send().await?.error_for_status()?.json().await?;
            let track = response.data.into_iter().next().ok_or_else(|| {
                LoadError::Malformed("the media service answered for no Track".to_owned())
            })?;
            if let Some(error) = track.errors.into_iter().next() {
                return Err(LoadError::Unavailable(error.message));
            }
            let media = track.media.into_iter().next().ok_or_else(|| {
                LoadError::Unavailable(format!(
                    "Deezer has no media for this Track in {}.",
                    formats.join(", ")
                ))
            })?;
            // A format above the cap would break the Listener's setting.
            let Some(quality) = max_quality
                .and_below()
                .find(|quality| quality.format() == media.format)
            else {
                return Err(LoadError::Malformed(format!(
                    "the media service served {}, which was not asked for",
                    media.format
                )));
            };
            if media.cipher.kind != CIPHER {
                return Err(LoadError::Malformed(format!(
                    "the media is encrypted with {}, not {CIPHER}",
                    media.cipher.kind
                )));
            }
            let url = media
                .sources
                .into_iter()
                .next()
                .map(|source| source.url)
                .ok_or_else(|| LoadError::Malformed("the media has no source".to_owned()))?;
            Ok((url, quality))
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
                .map_err(|error| LoadError::Failed(Error::Unreachable(error.to_string())))?;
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
    formats: Vec<FormatChoice>,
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
    format: String,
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
