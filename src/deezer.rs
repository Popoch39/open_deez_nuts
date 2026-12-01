//! The Deezer layer: the official public API and the private web API behind
//! one interface (ADR 0002).

mod images;
mod media;
mod private_api;
mod public_api;
mod rate_limit;
mod stream_cipher;
mod stream_key;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::clock::Clock;
use crate::media::Media;
use media::Filled;
pub use media::{DownloadStop, MediaDownload, Quality};
use rate_limit::RateLimiter;
use stream_cipher::TrackCipher;
pub use stream_cipher::decrypt_stream;
pub use stream_key::{
    ConfiguredKey, KeyError, KeyFingerprint, KeySource, KeySourceError, StreamKey, StreamKeys,
    WebPlayer, key_from_bundle,
};

/// Requests allowed to each Deezer upstream budget in any
/// `RATE_LIMIT_WINDOW`.
const RATE_LIMIT_REQUESTS: usize = 10;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);

/// How much of a Track's media must have arrived before it can start
/// playing: its header and the first seconds of audio.
const PLAYABLE_FROM: u64 = 128 * 1024;

/// Base URLs of the two Deezer upstreams. Injected so that tests can point
/// them at a local server replaying recorded responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// Official, unauthenticated API: catalogue, search, Covers.
    pub public_api: String,
    /// Private web API: sign-in, Mix, track tokens, Listen reporting, the
    /// Library.
    pub private_api: String,
    /// Media service: turns track tokens into media URLs.
    pub media: String,
    /// The CDN that serves Covers.
    pub images: String,
}

impl Endpoints {
    pub fn production() -> Self {
        Self {
            public_api: "https://api.deezer.com".to_owned(),
            private_api: "https://www.deezer.com".to_owned(),
            media: "https://media.deezer.com".to_owned(),
            images: "https://cdn-images.dzcdn.net".to_owned(),
        }
    }
}

/// Deezer's id of a Track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrackId(u64);

/// Deezer's id of an Album.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AlbumId(u64);

/// Deezer's id of an Artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArtistId(u64);

/// Deezer's id of a Playlist. Deezer also stores the Favorites as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlaylistId(u64);

impl TrackId {
    pub const fn new(id: u64) -> Self {
        Self(id)
    }
}

impl fmt::Display for TrackId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl fmt::Display for AlbumId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl fmt::Display for ArtistId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl fmt::Display for PlaylistId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// One of the Listener's Playlists, created or followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: PlaylistId,
    pub title: String,
    pub track_count: usize,
}

/// How many Tracks of the Favorites are asked for at once, as the web
/// player does.
const FAVORITES_BATCH: usize = 40;

/// The Tracks the Listener marked as Favorites, by id only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FavoriteIds {
    /// The playlist Deezer stores them in, which their Listens name.
    pub playlist_id: PlaylistId,
    /// Oldest Favorite first.
    tracks: Vec<TrackId>,
}

impl FavoriteIds {
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = TrackId> {
        self.tracks.iter().copied()
    }

    /// The ids in the batches their Tracks are to be asked for in, oldest
    /// first as the web player asks.
    pub fn batches(&self) -> impl Iterator<Item = &[TrackId]> {
        self.tracks.chunks(FAVORITES_BATCH)
    }

    /// `tracks`, newest Favorite first, as Deezer lists the Favorites.
    pub fn newest_first(&self, mut tracks: Vec<Track>) -> Vec<Track> {
        let marked: HashMap<TrackId, usize> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(order, id)| (*id, order))
            .collect();
        tracks.sort_by_key(|track| Reverse(marked.get(&track.id).copied()));
        tracks
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Duration,
    /// False when Deezer is known not to serve this Track (removed, or
    /// blocked in the Listener's country). True does not promise that it
    /// will play.
    pub playable: bool,
    /// The Cover of its Album, when Deezer names one.
    pub cover: Option<CoverId>,
    /// What Deezer sent with it when it came in a Mix.
    pub mix_payload: Option<MixPayload>,
}

/// The recommendation data Deezer sends with each Track of a Mix. Opaque to
/// the player: it goes back with the Track's Listen as it came, as the web
/// player's does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixPayload(serde_json::Map<String, serde_json::Value>);

/// How Deezer names a Cover on its image CDN, the same for every size. An
/// Artist's Picture is named the same way and drawn as a Cover is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoverId {
    /// The CDN folder the image is in: Covers and Pictures each have
    /// their own.
    folder: &'static str,
    name: String,
}

impl CoverId {
    /// The Cover named `text`, or `None` unless `text` can stand in a URL
    /// path as it is: Deezer names Covers with hexadecimal digests, and
    /// sends an empty name for none.
    pub fn new(text: &str) -> Option<Self> {
        Self::in_folder("cover", text)
    }

    /// The Picture named `text`, under the same conditions.
    pub fn of_artist(text: &str) -> Option<Self> {
        Self::in_folder("artist", text)
    }

    fn in_folder(folder: &'static str, text: &str) -> Option<Self> {
        (!text.is_empty()
            && text
                .chars()
                .all(|character| character.is_ascii_alphanumeric()))
        .then(|| Self {
            folder,
            name: text.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub id: AlbumId,
    pub title: String,
    pub artist: String,
    /// Unknown when the Album is listed for its Artist.
    pub track_count: Option<u32>,
    /// The year of release, when it was listed with it.
    pub year: Option<u16>,
    /// Its Cover, when Deezer names one.
    pub cover: Option<CoverId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artist {
    pub id: ArtistId,
    pub name: String,
    pub album_count: u32,
    /// Their Picture, when Deezer has one.
    pub picture: Option<CoverId>,
}

#[derive(Debug)]
pub enum Error {
    /// Deezer could not be reached: the network is down, or the connection
    /// dropped before the answer was complete. Worth retrying.
    Unreachable(String),
    /// Deezer answered with an HTTP error, or with a body that could not be
    /// read as expected.
    Http(reqwest::Error),
    /// Deezer answered with an error of its own in the response body.
    Api { code: u32, message: String },
    /// The private gateway answered with errors of its own.
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(error) => write!(formatter, "Deezer is unreachable: {error}"),
            Self::Http(error) => write!(formatter, "Deezer answered with an error: {error}"),
            Self::Api { code, message } => {
                write!(formatter, "Deezer refused the request ({code}): {message}")
            }
            Self::Refused(errors) => write!(formatter, "Deezer refused the request: {errors}"),
        }
    }
}

impl std::error::Error for Error {}

/// The Listener's credential. It must never reach the screen, a log or an
/// error message, so it has no `Display` and its `Debug` is redacted.
#[derive(Clone)]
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

/// What Deezer handed out when it accepted an ARL, needed for every later
/// call to the private web API. As secret as the ARL itself.
#[derive(Clone)]
pub struct Session {
    arl: Arl,
    /// The session cookie Deezer set, if it set one.
    sid: Option<String>,
    /// Sent with every gateway call but the account one.
    api_token: String,
    /// Sent to the media service.
    license_token: String,
    /// The Listener's id, which names whose Playlists to list.
    user_id: u64,
}

impl Session {
    /// The `Cookie` header for the gateway.
    fn cookie(&self) -> String {
        match &self.sid {
            Some(sid) => format!("arl={}; sid={sid}", self.arl.expose()),
            None => format!("arl={}", self.arl.expose()),
        }
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Session(<redacted>)")
    }
}

/// Why a Track's media could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    /// Deezer could not be reached.
    Failed(Error),
    /// Deezer declined to serve this Track.
    Unavailable(String),
    /// Deezer answered in a way this version of the player does not
    /// understand: something changed on Deezer's side.
    Changed(String),
    /// Deezer's answer about this Track in particular is not one this
    /// version of the player understands; other Tracks may still play.
    Malformed(String),
    /// No stream key could be found to decrypt the media with.
    NoKey(KeyError),
    /// Deezer no longer accepts the session: either it went stale, or the
    /// ARL it was opened with expired or was revoked. Checking the ARL again
    /// tells which.
    SessionExpired,
}

impl From<reqwest::Error> for LoadError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_decode() {
            Self::Changed(format!("unexpected response: {error}"))
        } else {
            Self::Failed(Error::from(error))
        }
    }
}

/// A Track's media, decrypted, in memory only (ADR 0001): enough of it to
/// start playing, the rest on its way.
pub struct LoadedTrack {
    /// The Track whose media this is: the one asked for, or the one Deezer
    /// serves in its place.
    pub track_id: TrackId,
    pub media: Media,
    /// The format the media service served it in.
    pub quality: Quality,
    /// The download of the rest, to carry on with; `None` once all of it
    /// has arrived.
    pub rest: Option<Box<MediaDownload>>,
}

/// One play of a Track, to report to Deezer once it is over for the player
/// (ADR 0002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    pub track_id: TrackId,
    pub quality: Quality,
    pub context: ListenContext,
    /// When the Track started playing.
    pub started: SystemTime,
    /// Time spent playing, pauses left out.
    pub heard: Duration,
    pub pauses: u32,
    pub seeks: u32,
    /// The Track that took over, when another one did.
    pub next_track_id: Option<TrackId>,
    /// What came with the Track, when it came in a Mix.
    pub mix_payload: Option<MixPayload>,
}

/// Where the Listener started the Track from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenContext {
    /// From the results of this search.
    Search { query: String },
    /// From the Tracks of Album `album_id`.
    Album { album_id: AlbumId },
    /// From the Top Tracks of Artist `artist_id`.
    TopTracks { artist_id: ArtistId },
    /// From a Mix seeded by Track `seed_id`.
    Mix { seed_id: TrackId },
    /// From the Favorites, stored by Deezer as Playlist `playlist_id`.
    Favorites { playlist_id: PlaylistId },
    /// From the Tracks of Playlist `playlist_id`.
    Playlist { playlist_id: PlaylistId },
}

/// Why a Listen could not be reported.
#[derive(Debug)]
pub enum ReportError {
    /// Deezer could not be reached, or refused the Listen itself.
    Failed(Error),
    /// Deezer no longer accepts the session, so it did not count the Listen:
    /// it is to be reported again once the session is renewed.
    SessionExpired,
}

/// The request was not sent, to stay within the client-side rate limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    /// How long until a request can be sent.
    pub retry_after: Duration,
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        if is_network_loss(&error) {
            Self::Unreachable(error.to_string())
        } else {
            Self::Http(error)
        }
    }
}

/// Whether `error` is the network failing rather than Deezer answering.
fn is_network_loss(error: &reqwest::Error) -> bool {
    error.is_connect() || error.is_timeout() || error.is_request() || error.is_body()
}

/// Without these, a connection that silently stops answering, as when the
/// network goes away mid-request, would hang a request forever instead of
/// failing so that it can be retried. There is no overall timeout: a whole
/// media file can take a while to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    /// The longest wait for any part of an answer.
    pub read: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            read: Duration::from_secs(30),
        }
    }
}

/// The HTTP client every call to Deezer goes through.
fn http_client() -> reqwest::Client {
    http_client_with(Timeouts::default())
}

fn http_client_with(timeouts: Timeouts) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(timeouts.connect)
        .read_timeout(timeouts.read)
        .build()
        .expect("the HTTP client configuration is valid")
}

/// The one entry point to Deezer for the rest of the application.
pub struct Deezer {
    public_api: public_api::PublicApi,
    images: images::ImageCdn,
    private_api: private_api::PrivateApi,
    media: media::MediaService,
    stream_keys: StreamKeys,
    max_quality: Quality,
    clock: Arc<dyn Clock>,
    /// The private web API and the media service, which see the Listener's
    /// account: the surface that could get it blocked (ADR 0002).
    rate_limiter: Mutex<RateLimiter>,
    /// The official public API: unauthenticated catalogue browsing, which
    /// Deezer meters per address at 50 requests every 5 seconds. Limited
    /// on its own so that browsing the catalogue does not hold back
    /// playback and Listens, while staying far below that quota.
    catalogue_rate_limiter: Mutex<RateLimiter>,
}

impl Deezer {
    pub fn new(endpoints: Endpoints, clock: Arc<dyn Clock>, stream_keys: StreamKeys) -> Self {
        Self::with_timeouts(endpoints, Timeouts::default(), clock, stream_keys)
    }

    /// Gives up on a request to Deezer after `timeouts`.
    pub fn with_timeouts(
        endpoints: Endpoints,
        timeouts: Timeouts,
        clock: Arc<dyn Clock>,
        stream_keys: StreamKeys,
    ) -> Self {
        let http = http_client_with(timeouts);
        Self {
            public_api: public_api::PublicApi::new(endpoints.public_api, http.clone()),
            images: images::ImageCdn::new(endpoints.images, http.clone()),
            private_api: private_api::PrivateApi::new(endpoints.private_api, http.clone()),
            media: media::MediaService::new(endpoints.media, http),
            stream_keys,
            max_quality: Quality::default(),
            clock,
            rate_limiter: Mutex::new(RateLimiter::new(RATE_LIMIT_REQUESTS, RATE_LIMIT_WINDOW)),
            catalogue_rate_limiter: Mutex::new(RateLimiter::new(
                RATE_LIMIT_REQUESTS,
                RATE_LIMIT_WINDOW,
            )),
        }
    }

    /// Never loads a Track in a better format than `max_quality`.
    pub fn with_max_quality(self, max_quality: Quality) -> Self {
        Self {
            max_quality,
            ..self
        }
    }

    /// Searches the catalogue for Tracks. The request is built now and sent
    /// when the returned future is polled, on whatever runtime runs it.
    pub fn search_tracks(
        &self,
        query: &str,
    ) -> Result<impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static, RateLimited> {
        self.take_catalogue_slot()?;
        Ok(self.public_api.search_tracks(query))
    }

    /// Searches the catalogue for Albums.
    pub fn search_albums(
        &self,
        query: &str,
    ) -> Result<impl Future<Output = Result<Vec<Album>, Error>> + Send + 'static, RateLimited> {
        self.take_catalogue_slot()?;
        Ok(self.public_api.search_albums(query))
    }

    /// Searches the catalogue for Artists.
    pub fn search_artists(
        &self,
        query: &str,
    ) -> Result<impl Future<Output = Result<Vec<Artist>, Error>> + Send + 'static, RateLimited>
    {
        self.take_catalogue_slot()?;
        Ok(self.public_api.search_artists(query))
    }

    /// The Top Tracks of Artist `artist_id`, most popular first.
    pub fn top_tracks(
        &self,
        artist_id: ArtistId,
    ) -> Result<impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static, RateLimited> {
        self.take_catalogue_slot()?;
        Ok(self.public_api.top_tracks(artist_id))
    }

    /// The Albums of `artist`, newest first.
    pub fn artist_albums(
        &self,
        artist: &Artist,
    ) -> Result<impl Future<Output = Result<Vec<Album>, Error>> + Send + 'static, RateLimited> {
        self.take_catalogue_slot()?;
        Ok(self.public_api.artist_albums(artist))
    }

    /// The Tracks of Album `album_id`, in order.
    pub fn album_tracks(
        &self,
        album_id: AlbumId,
    ) -> Result<impl Future<Output = Result<Vec<Track>, Error>> + Send + 'static, RateLimited> {
        self.take_catalogue_slot()?;
        Ok(self.public_api.album_tracks(album_id))
    }

    /// Checks with Deezer that `arl` belongs to an account on a paid offer.
    pub fn sign_in(
        &self,
        arl: &Arl,
    ) -> Result<impl Future<Output = Result<Session, SignInError>> + Send + 'static, RateLimited>
    {
        self.take_request_slots(1)?;
        Ok(self.private_api.check_account(arl))
    }

    /// Checks the session's ARL again, for a fresh session once Deezer no
    /// longer accepts this one. Fails as signing in does.
    pub fn renew(
        &self,
        session: &Session,
    ) -> Result<impl Future<Output = Result<Session, SignInError>> + Send + 'static, RateLimited>
    {
        self.sign_in(&session.arl)
    }

    /// Fetches the media of Track `track_id` and decrypts it, in memory
    /// only (ADR 0001), until enough of it has arrived to start playing.
    pub fn load_track(
        &self,
        session: &Session,
        track_id: TrackId,
    ) -> Result<impl Future<Output = Result<LoadedTrack, LoadError>> + Send + 'static, RateLimited>
    {
        // The track data and the media URL, plus the web player while the
        // key has not been retrieved. The download itself is from the CDN.
        let key_requests = usize::from(self.stream_keys.cached().is_none());
        self.take_request_slots(2 + key_requests)?;
        let key = self.stream_keys.resolve();
        let track_token = self.private_api.track_token(session, track_id);
        let media_service = self.media.clone();
        let license_token = session.license_token.clone();
        let max_quality = self.max_quality;
        Ok(async move {
            let key = key.await?;
            let (served_id, track_token) = track_token.await?;
            let (url, quality) = media_service
                .media_url(&license_token, &track_token, max_quality)
                .await?;
            let (media, mut download) = media_service
                .download(&url, TrackCipher::new(served_id, &key))
                .await?;
            let rest = match download
                .fill(PLAYABLE_FROM)
                .await
                .map_err(LoadError::Failed)?
            {
                Filled::Complete => None,
                Filled::Enough | Filled::Abandoned => Some(Box::new(download)),
            };
            Ok(LoadedTrack {
                track_id: served_id,
                media,
                quality,
                rest,
            })
        })
    }

    /// Reports `listen` to Deezer, as its web player does when a Track is
    /// over.
    pub fn report_listen(
        &self,
        session: &Session,
        listen: &Listen,
    ) -> Result<impl Future<Output = Result<(), ReportError>> + Send + 'static, RateLimited> {
        self.take_request_slots(1)?;
        Ok(self.private_api.report_listen(session, listen))
    }

    /// The Tracks of a Mix seeded by Track `seed_id`. Fails as a load
    /// does: Deezer unreachable, refusing, or answering in an unknown way.
    pub fn mix(
        &self,
        session: &Session,
        seed_id: TrackId,
    ) -> Result<impl Future<Output = Result<Vec<Track>, LoadError>> + Send + 'static, RateLimited>
    {
        self.take_request_slots(1)?;
        Ok(self.private_api.mix(session, seed_id))
    }

    /// The ids of the Listener's Favorites.
    pub fn favorite_ids(
        &self,
        session: &Session,
    ) -> Result<impl Future<Output = Result<FavoriteIds, LoadError>> + Send + 'static, RateLimited>
    {
        self.take_request_slots(1)?;
        Ok(self.private_api.favorite_ids(session))
    }

    /// The Tracks `ids` name, in that order: one of
    /// [`FavoriteIds::batches`] at a time.
    pub fn tracks(
        &self,
        session: &Session,
        ids: &[TrackId],
    ) -> Result<impl Future<Output = Result<Vec<Track>, LoadError>> + Send + 'static, RateLimited>
    {
        self.take_request_slots(1)?;
        Ok(self.private_api.tracks(session, ids))
    }

    /// The Listener's Playlists, created and followed.
    pub fn playlists(
        &self,
        session: &Session,
    ) -> Result<impl Future<Output = Result<Vec<Playlist>, LoadError>> + Send + 'static, RateLimited>
    {
        self.take_request_slots(1)?;
        Ok(self.private_api.playlists(session))
    }

    /// Every Track of Playlist `playlist_id`, in its order.
    pub fn playlist_tracks(
        &self,
        session: &Session,
        playlist_id: PlaylistId,
    ) -> Result<impl Future<Output = Result<Vec<Track>, LoadError>> + Send + 'static, RateLimited>
    {
        self.take_request_slots(1)?;
        Ok(self.private_api.playlist_tracks(session, playlist_id))
    }

    /// Marks Track `track_id`, started from `context`, as a Favorite.
    pub fn add_favorite(
        &self,
        session: &Session,
        track_id: TrackId,
        context: &ListenContext,
    ) -> Result<impl Future<Output = Result<(), LoadError>> + Send + 'static, RateLimited> {
        self.take_request_slots(1)?;
        Ok(self.private_api.add_favorite(session, track_id, context))
    }

    /// Unmarks Track `track_id`, started from `context`, as a Favorite.
    pub fn remove_favorite(
        &self,
        session: &Session,
        track_id: TrackId,
        context: &ListenContext,
    ) -> Result<impl Future<Output = Result<(), LoadError>> + Send + 'static, RateLimited> {
        self.take_request_slots(1)?;
        Ok(self.private_api.remove_favorite(session, track_id, context))
    }

    /// Takes a slot of the public API's own budget.
    fn take_catalogue_slot(&self) -> Result<(), RateLimited> {
        self.catalogue_rate_limiter
            .lock()
            .expect("rate limiter lock poisoned")
            .acquire(self.clock.now(), 1)
            .map_err(|retry_after| RateLimited { retry_after })
    }

    /// Fetches Cover `cover`, encoded as the CDN serves it. Not rate-limited:
    /// like media downloads, it goes to a CDN, not to Deezer's APIs.
    pub fn cover(
        &self,
        cover: &CoverId,
    ) -> impl Future<Output = Result<Vec<u8>, Error>> + Send + 'static {
        self.images.cover(cover)
    }

    /// Where Cover `cover` is on the CDN, for others to fetch.
    pub fn cover_url(&self, cover: &CoverId) -> String {
        self.images.url(cover)
    }

    /// Takes `requests` slots at once, or none.
    fn take_request_slots(&self, requests: usize) -> Result<(), RateLimited> {
        self.rate_limiter
            .lock()
            .expect("rate limiter lock poisoned")
            .acquire(self.clock.now(), requests)
            .map_err(|retry_after| RateLimited { retry_after })
    }
}
