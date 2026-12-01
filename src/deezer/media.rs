//! Deezer's media service and CDN: from a track token to the media,
//! decrypted as it arrives and held in memory only (ADR 0001).

use std::future::Future;

use reqwest::StatusCode;
use reqwest::header::RANGE;
use serde::{Deserialize, Serialize};

use super::stream_cipher::{CHUNK, TrackCipher};
use super::{Error, LoadError};
use crate::media::{Media, MediaWriter};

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
    pub fn new(base_url: String, http: reqwest::Client) -> Self {
        Self { http, base_url }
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

    /// Starts downloading the media at `url`, decrypted with `cipher`.
    pub fn download(
        &self,
        url: &str,
        cipher: TrackCipher,
    ) -> impl Future<Output = Result<(Media, MediaDownload), LoadError>> + Send + 'static {
        let request = self.http.get(url);
        let http = self.http.clone();
        let url = url.to_owned();
        async move {
            let response = request.send().await?.error_for_status()?;
            let (media, writer) = Media::arriving(response.content_length());
            Ok((
                media,
                MediaDownload {
                    http,
                    url,
                    cipher,
                    writer,
                    response: Some(response),
                    partial: Vec::new(),
                    unwanted: 0,
                },
            ))
        }
    }
}

/// A Track's media on its way from the CDN, decrypted as it arrives.
pub struct MediaDownload {
    http: reqwest::Client,
    url: String,
    cipher: TrackCipher,
    writer: MediaWriter,
    /// The answer being read, until the connection is lost.
    response: Option<reqwest::Response>,
    /// What has arrived of a chunk not complete yet: the stream is
    /// decrypted a whole chunk at a time.
    partial: Vec<u8>,
    /// Bytes still to drop from the answer: those that had already
    /// arrived, when the CDN sends the media from its start again.
    unwanted: u64,
}

/// How far a download went.
pub(super) enum Filled {
    /// At least as far as asked.
    Enough,
    /// All of the media has arrived.
    Complete,
    /// Nothing plays the media any more.
    Abandoned,
}

/// Why a download stopped.
pub enum DownloadStop {
    /// There is nothing more to do: all of the media arrived, the rest
    /// never will and the player says so once it gets there, or nothing
    /// plays it any more.
    Over,
    /// The network was lost: the download is to resume where it stopped
    /// once it is back.
    NetworkLost(Box<MediaDownload>),
}

impl MediaDownload {
    /// Downloads the rest of the media.
    pub async fn finish(mut self: Box<Self>) -> DownloadStop {
        match self.fill(u64::MAX).await {
            Ok(_) => DownloadStop::Over,
            Err(Error::Unreachable(_)) => DownloadStop::NetworkLost(self),
            Err(error) => {
                self.writer.break_off(error.to_string());
                DownloadStop::Over
            }
        }
    }

    /// Downloads until at least `bytes` of the media have arrived, or all
    /// of it.
    pub(super) async fn fill(&mut self, bytes: u64) -> Result<Filled, Error> {
        loop {
            let Some(received) = self.writer.received() else {
                return Ok(Filled::Abandoned);
            };
            if received >= bytes {
                return Ok(Filled::Enough);
            }
            let mut response = match self.response.take() {
                Some(response) => response,
                None => self.resume(received).await?,
            };
            // Reading raw bytes decodes nothing, so a failure here is the
            // connection dropping mid-download, not an answer odn does not
            // understand. The answer goes with it.
            let Some(chunk) = response
                .chunk()
                .await
                .map_err(|error| Error::Unreachable(error.to_string()))?
            else {
                // A stream ends on a partial chunk, which is never
                // encrypted.
                self.writer.append(&self.partial);
                self.writer.complete();
                return Ok(Filled::Complete);
            };
            self.response = Some(response);
            if !self.receive(&chunk) {
                return Ok(Filled::Abandoned);
            }
        }
    }

    /// Asks the CDN for the media from `position` on, a chunk boundary:
    /// only whole chunks are kept.
    async fn resume(&mut self, position: u64) -> Result<reqwest::Response, Error> {
        self.partial.clear();
        let response = self
            .http
            .get(&self.url)
            .header(RANGE, format!("bytes={position}-"))
            .send()
            .await?
            .error_for_status()?;
        self.unwanted = if response.status() == StatusCode::PARTIAL_CONTENT {
            0
        } else {
            position
        };
        Ok(response)
    }

    /// Decrypts and keeps the whole chunks `bytes` completes. Returns
    /// `false` once nothing plays the media any more.
    fn receive(&mut self, bytes: &[u8]) -> bool {
        let unwanted = usize::try_from(self.unwanted)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        self.unwanted -= unwanted as u64;
        self.partial.extend_from_slice(&bytes[unwanted..]);
        let whole = self.partial.len() / CHUNK * CHUNK;
        let Some(received) = self.writer.received() else {
            return false;
        };
        let first_index = received / CHUNK as u64;
        for (index, chunk) in (first_index..).zip(self.partial[..whole].chunks_mut(CHUNK)) {
            self.cipher.decrypt_chunk(index, chunk);
        }
        let kept = self.writer.append(&self.partial[..whole]);
        self.partial.drain(..whole);
        kept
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
