//! Deezer's private web API: the internal gateway its web player talks to
//! (ADR 0002). Only for what the public API cannot do.

use std::collections::BTreeMap;
use std::future::Future;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, SystemTime};

use reqwest::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use super::{
    Arl, CoverId, Error, FavoriteIds, Listen, ListenContext, LoadError, MixPayload, Playlist,
    PlaylistId, ReportError, Session, SignInError, Track, TrackId,
};

pub struct PrivateApi {
    http: reqwest::Client,
    base_url: String,
}

impl PrivateApi {
    pub fn new(base_url: String, http: reqwest::Client) -> Self {
        Self { http, base_url }
    }

    /// Reads the account the ARL belongs to and decides whether it may sign
    /// in.
    pub fn check_account(
        &self,
        arl: &Arl,
    ) -> impl Future<Output = Result<Session, SignInError>> + Send + 'static {
        // The account call is the one that hands out the API token, so it
        // is sent without one.
        let request = self
            .gateway("deezer.getUserData", "")
            .header(COOKIE, format!("arl={}", arl.expose()))
            .header(CONTENT_TYPE, "application/json")
            .body("{}");
        let arl = arl.clone();
        async move {
            let response = async {
                let response = request.send().await?.error_for_status()?;
                let sid = session_cookie(&response);
                let body: GatewayResponse<UserData> = response.json().await?;
                Ok::<_, Error>((body.results, sid))
            };
            let (user_data, sid) = response.await.map_err(SignInError::Failed)?;
            user_data.sign_in(arl, sid)
        }
    }

    /// The Track whose media plays for Track `track_id`, itself or the one
    /// Deezer serves in its place, and the track token the media service
    /// wants for it.
    pub fn track_token(
        &self,
        session: &Session,
        track_id: TrackId,
    ) -> impl Future<Output = Result<(TrackId, String), LoadError>> + Send + 'static {
        let request = self
            .gateway("song.getListData", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&ListDataRequest {
                sng_ids: [track_id.0],
            });
        async move {
            let response: GatewayReply<ListData> =
                request.send().await?.error_for_status()?.json().await?;
            let list = response.into_results()?;
            let unavailable =
                || LoadError::Unavailable("Deezer has no media for this Track.".to_owned());
            let track = list.data.into_iter().next().ok_or_else(unavailable)?;
            let (id, track) = if track.available() {
                (track_id, track)
            } else {
                // The web player plays the fallback in its place, with its
                // own id and token.
                let fallback = track.fallback.ok_or_else(unavailable)?;
                let id = fallback.id.as_deref().and_then(|id| id.parse().ok());
                let id = id.ok_or_else(|| {
                    LoadError::Malformed("the Track's fallback has no id".to_owned())
                })?;
                (TrackId(id), *fallback)
            };
            let track_token = track.track_token.ok_or_else(|| {
                LoadError::Malformed("the Track's data has no track token".to_owned())
            })?;
            Ok((id, track_token))
        }
    }

    /// Sends `listen` the way the web player's `log.listen` does.
    pub fn report_listen(
        &self,
        session: &Session,
        listen: &Listen,
    ) -> impl Future<Output = Result<(), ReportError>> + Send + 'static {
        let request = self
            .gateway("log.listen", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&ListenRequest {
                params: ListenParams::new(listen),
            });
        async move {
            let response = async {
                let response: GatewayReply<IgnoredAny> =
                    request.send().await?.error_for_status()?.json().await?;
                Ok::<_, Error>(response)
            };
            let response = response.await.map_err(ReportError::Failed)?;
            if response.session_refused() {
                return Err(ReportError::SessionExpired);
            }
            match response.refusal() {
                None => Ok(()),
                Some(errors) if errors.is_empty() => Err(ReportError::Failed(Error::Refused(
                    "no reason given".to_owned(),
                ))),
                Some(errors) => Err(ReportError::Failed(Error::Refused(errors.join(", ")))),
            }
        }
    }

    /// The Tracks of a Mix seeded by Track `seed_id`, in the order Deezer
    /// suggests them.
    pub fn mix(
        &self,
        session: &Session,
        seed_id: TrackId,
    ) -> impl Future<Output = Result<Vec<Track>, LoadError>> + Send + 'static {
        let request = self
            .gateway("song.getSearchTrackMix", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&MixRequest {
                sng_id: seed_id.to_string(),
                start_with_input_track: false,
            });
        async move {
            let response: GatewayReply<ListData> =
                request.send().await?.error_for_status()?.json().await?;
            response
                .into_results()?
                .data
                .into_iter()
                .map(TrackData::into_track)
                .collect()
        }
    }

    /// The ids of the Listener's Favorites, all in one call.
    pub fn favorite_ids(
        &self,
        session: &Session,
    ) -> impl Future<Output = Result<FavoriteIds, LoadError>> + Send + 'static {
        // Without the checksum of an earlier answer, the gateway always
        // sends the whole list.
        let request = self
            .gateway("song.getFavoriteIds", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&FavoriteIdsRequest {
                start: 0,
                nb: ALL_FAVORITES,
            });
        async move {
            let response: GatewayReply<FavoriteIdsData> =
                request.send().await?.error_for_status()?.json().await?;
            response.into_results()?.into_favorite_ids()
        }
    }

    /// The Tracks `ids` name, in that order.
    pub fn tracks(
        &self,
        session: &Session,
        ids: &[TrackId],
    ) -> impl Future<Output = Result<Vec<Track>, LoadError>> + Send + 'static {
        let request = self
            .gateway("song.getListData", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&TracksRequest {
                sng_ids: ids.iter().map(TrackId::to_string).collect(),
            });
        async move {
            let response: GatewayReply<ListData> =
                request.send().await?.error_for_status()?.json().await?;
            response
                .into_results()?
                .data
                .into_iter()
                .map(TrackData::into_track)
                .collect()
        }
    }

    /// The Listener's Playlists, created and followed, as their profile
    /// lists them.
    pub fn playlists(
        &self,
        session: &Session,
    ) -> impl Future<Output = Result<Vec<Playlist>, LoadError>> + Send + 'static {
        let request = self
            .gateway("deezer.pageProfile", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&PlaylistsRequest {
                user_id: session.user_id.to_string(),
                tab: "playlists",
                nb: ALL_PLAYLISTS,
            });
        async move {
            let response: GatewayReply<ProfileData> =
                request.send().await?.error_for_status()?.json().await?;
            response
                .into_results()?
                .tab
                .playlists
                .data
                .into_iter()
                .map(PlaylistRecord::into_playlist)
                .collect()
        }
    }

    /// Every Track of Playlist `playlist_id`, in its order, all in one call.
    pub fn playlist_tracks(
        &self,
        session: &Session,
        playlist_id: PlaylistId,
    ) -> impl Future<Output = Result<Vec<Track>, LoadError>> + Send + 'static {
        let request = self
            .gateway("playlist.getSongs", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&PlaylistTracksRequest {
                playlist_id: playlist_id.to_string(),
                start: 0,
                nb: ALL_PLAYLIST_TRACKS,
            });
        async move {
            let response: GatewayReply<ListData> =
                request.send().await?.error_for_status()?.json().await?;
            response
                .into_results()?
                .data
                .into_iter()
                .map(TrackData::into_track)
                .collect()
        }
    }

    /// Marks Track `track_id` as a Favorite, from where it was started.
    pub fn add_favorite(
        &self,
        session: &Session,
        track_id: TrackId,
        context: &ListenContext,
    ) -> impl Future<Output = Result<(), LoadError>> + Send + 'static {
        self.change_favorites("song.addFavorites", session, track_id, context)
    }

    /// Unmarks Track `track_id` as a Favorite.
    pub fn remove_favorite(
        &self,
        session: &Session,
        track_id: TrackId,
        context: &ListenContext,
    ) -> impl Future<Output = Result<(), LoadError>> + Send + 'static {
        self.change_favorites("song.removeFavorites", session, track_id, context)
    }

    fn change_favorites(
        &self,
        method: &str,
        session: &Session,
        track_id: TrackId,
        context: &ListenContext,
    ) -> impl Future<Output = Result<(), LoadError>> + Send + 'static {
        let request = self
            .gateway(method, &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&FavoritesRequest {
                ids: [track_id.to_string()],
                context: ListenContextRecord::new(context),
            });
        async move {
            let response: GatewayReply<IgnoredAny> =
                request.send().await?.error_for_status()?.json().await?;
            response.into_results().map(|_| ())
        }
    }

    /// Every gateway call is a POST to the same URL, the method named in the
    /// query.
    fn gateway(&self, method: &str, api_token: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}/ajax/gw-light.php", self.base_url))
            .query(&[
                ("method", method),
                ("input", "3"),
                ("api_version", "1.0"),
                ("api_token", api_token),
            ])
    }
}

/// The value of the session cookie the response sets, if it sets one.
fn session_cookie(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| {
            let pair = cookie.split(';').next()?.trim();
            pair.strip_prefix("sid=").map(str::to_owned)
        })
}

#[derive(Deserialize)]
struct GatewayResponse<T> {
    results: T,
}

/// The gateway's error code for a call made with a session it no longer
/// accepts.
const SESSION_REFUSED: &str = "VALID_TOKEN_REQUIRED";

/// A gateway response that may carry an error instead of results.
#[derive(Deserialize)]
struct GatewayReply<T> {
    error: GatewayError,
    results: GatewayResults<T>,
}

/// Results are only read once there is no error: with an error, the gateway
/// sends them empty, in a shape that is not the one expected.
#[derive(Deserialize)]
#[serde(untagged)]
enum GatewayResults<T> {
    Expected(T),
    Unexpected(IgnoredAny),
}

/// An empty list when all went well, else usually an object of error codes
/// to messages.
#[derive(Deserialize)]
#[serde(untagged)]
enum GatewayError {
    List(Vec<IgnoredAny>),
    Codes(BTreeMap<String, String>),
}

impl<T> GatewayReply<T> {
    /// `None` when all went well, else the errors as `code: message`,
    /// which may be none that can be told.
    fn refusal(&self) -> Option<Vec<String>> {
        match &self.error {
            GatewayError::List(errors) if errors.is_empty() => None,
            GatewayError::List(_) => Some(Vec::new()),
            GatewayError::Codes(errors) => Some(
                errors
                    .iter()
                    .map(|(code, message)| format!("{code}: {message}"))
                    .collect(),
            ),
        }
    }

    /// Whether the gateway refused the call for the session it was made
    /// with.
    fn session_refused(&self) -> bool {
        matches!(&self.error, GatewayError::Codes(errors) if errors.contains_key(SESSION_REFUSED))
    }

    fn into_results(self) -> Result<T, LoadError> {
        if self.session_refused() {
            return Err(LoadError::SessionExpired);
        }
        match self.refusal() {
            None => {}
            Some(errors) if errors.is_empty() => {
                return Err(LoadError::Unavailable(
                    "Deezer refused the request.".to_owned(),
                ));
            }
            Some(errors) => {
                return Err(LoadError::Unavailable(format!(
                    "Deezer refused: {}.",
                    errors.join(", ")
                )));
            }
        }
        match self.results {
            GatewayResults::Expected(results) => Ok(results),
            GatewayResults::Unexpected(_) => Err(LoadError::Changed(
                "a gateway response has no results".to_owned(),
            )),
        }
    }
}

#[derive(Serialize)]
struct ListenRequest {
    params: ListenParams,
}

/// The fields the web player sends, in its own vocabulary.
#[derive(Serialize)]
struct ListenParams {
    media: ListenMedia,
    /// Always 0 in the web player.
    #[serde(rename = "type")]
    kind: u8,
    stat: ListenStat,
    /// Whole seconds heard.
    lt: u64,
    ctxt: ListenContextRecord,
    /// Recommendation data that comes with Mix Tracks; empty otherwise.
    payload: serde_json::Map<String, serde_json::Value>,
    ls: [u8; 0],
    /// When the Track started playing, as Unix seconds.
    ts_listen: u64,
    is_shuffle: bool,
    stream_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_media: Option<NextMedia>,
}

#[derive(Serialize)]
struct ListenMedia {
    id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<&'static str>,
}

impl ListenMedia {
    fn track(id: TrackId, format: Option<&'static str>) -> Self {
        Self {
            id: id.to_string(),
            kind: "song",
            format,
        }
    }
}

#[derive(Serialize)]
struct ListenStat {
    seek: u32,
    pause: u32,
    /// 1 when the audio came from the web player's cache, which this player
    /// does not have (ADR 0001).
    sync: u8,
}

#[derive(Serialize)]
struct ListenContextRecord {
    t: &'static str,
    id: ContextId,
}

/// The web player writes most context ids as strings, but a Playlist's as a
/// number.
#[derive(Serialize)]
#[serde(untagged)]
enum ContextId {
    Text(String),
    Number(u64),
}

impl ListenContextRecord {
    /// The context types and ids are those of the web player's own
    /// `log_contexts`: the page or list the Track was started from, and what
    /// identifies it there.
    fn new(context: &ListenContext) -> Self {
        let text = |id: String| ContextId::Text(id);
        let (t, id) = match context {
            ListenContext::Search { query } => ("search_page", text(query.clone())),
            ListenContext::Album { album_id } => ("album_page", text(album_id.to_string())),
            ListenContext::TopTracks { artist_id } => ("artist_top", text(artist_id.to_string())),
            ListenContext::Mix { seed_id } => ("track_mix_contextual", text(seed_id.to_string())),
            // The web player has no type of its own for the Favorites: it
            // reports them as the playlist they are stored in.
            ListenContext::Favorites { playlist_id } => {
                ("playlist_page", text(playlist_id.to_string()))
            }
            ListenContext::Playlist { playlist_id } => {
                ("playlist_page", ContextId::Number(playlist_id.0))
            }
        };
        Self { t, id }
    }
}

#[derive(Serialize)]
struct NextMedia {
    media: ListenMedia,
}

impl ListenParams {
    fn new(listen: &Listen) -> Self {
        Self {
            media: ListenMedia::track(listen.track_id, Some(listen.quality.format())),
            kind: 0,
            stat: ListenStat {
                seek: listen.seeks,
                pause: listen.pauses,
                sync: 0,
            },
            lt: listen.heard.as_secs(),
            ctxt: ListenContextRecord::new(&listen.context),
            payload: listen
                .mix_payload
                .as_ref()
                .map_or_else(serde_json::Map::new, |payload| payload.0.clone()),
            ls: [],
            ts_listen: listen
                .started
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            is_shuffle: false,
            stream_id: stream_id(),
            next_media: listen.next_track_id.map(|id| NextMedia {
                media: ListenMedia::track(id, None),
            }),
        }
    }
}

/// A random UUID v4, as the web player gives each Listen. The standard
/// library's randomly keyed hasher is random enough to tell Listens apart.
fn stream_id() -> String {
    let random = || RandomState::new().build_hasher().finish();
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&random().to_le_bytes());
    bytes[8..].copy_from_slice(&random().to_le_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

#[derive(Serialize)]
struct ListDataRequest {
    sng_ids: [u64; 1],
}

#[derive(Deserialize)]
struct ListData {
    data: Vec<TrackData>,
}

/// Ids as strings, as the web player sends them.
#[derive(Serialize)]
struct TracksRequest {
    sng_ids: Vec<String>,
}

/// More than any Listener has: the gateway hands every id over in one
/// call, without pages.
const ALL_FAVORITES: u32 = 10_000;

#[derive(Serialize)]
struct FavoriteIdsRequest {
    start: u32,
    nb: u32,
}

#[derive(Deserialize)]
struct FavoriteIdsData {
    data: Vec<FavoriteRecord>,
    playlist_id: String,
}

#[derive(Deserialize)]
struct FavoriteRecord {
    #[serde(rename = "SNG_ID")]
    id: String,
    /// Unix seconds.
    #[serde(rename = "DATE_FAVORITE")]
    marked: u64,
}

impl FavoriteIdsData {
    fn into_favorite_ids(mut self) -> Result<FavoriteIds, LoadError> {
        let changed =
            || LoadError::Changed("the Favorites are not described as expected".to_owned());
        // Deezer lists them oldest first, but its order is not promised.
        self.data.sort_by_key(|favorite| favorite.marked);
        let tracks = self
            .data
            .into_iter()
            .map(|favorite| favorite.id.parse().map(TrackId))
            .collect::<Result<_, _>>()
            .map_err(|_| changed())?;
        Ok(FavoriteIds {
            playlist_id: PlaylistId(self.playlist_id.parse().map_err(|_| changed())?),
            tracks,
        })
    }
}

/// More than any Listener has: the profile lists every Playlist in one
/// call.
const ALL_PLAYLISTS: u32 = 10_000;

#[derive(Serialize)]
struct PlaylistsRequest {
    /// A string, as the web player sends it.
    #[serde(rename = "USER_ID")]
    user_id: String,
    tab: &'static str,
    nb: u32,
}

#[derive(Deserialize)]
struct ProfileData {
    #[serde(rename = "TAB")]
    tab: ProfileTab,
}

#[derive(Deserialize)]
struct ProfileTab {
    playlists: PlaylistList,
}

#[derive(Deserialize)]
struct PlaylistList {
    data: Vec<PlaylistRecord>,
}

#[derive(Deserialize)]
struct PlaylistRecord {
    #[serde(rename = "PLAYLIST_ID")]
    id: String,
    #[serde(rename = "TITLE")]
    title: String,
    #[serde(rename = "NB_SONG")]
    track_count: usize,
}

impl PlaylistRecord {
    fn into_playlist(self) -> Result<Playlist, LoadError> {
        let id = self.id.parse().map_err(|_| {
            LoadError::Changed("a Playlist is not described as expected".to_owned())
        })?;
        Ok(Playlist {
            id: PlaylistId(id),
            title: self.title,
            track_count: self.track_count,
        })
    }
}

/// More than any Playlist holds: the gateway hands every Track over in one
/// call, without pages.
const ALL_PLAYLIST_TRACKS: u32 = 10_000;

#[derive(Serialize)]
struct PlaylistTracksRequest {
    /// A string, as the web player sends it.
    playlist_id: String,
    start: u32,
    nb: u32,
}

/// The web player sends the page the Track was marked from, as for a
/// Listen.
#[derive(Serialize)]
struct FavoritesRequest {
    #[serde(rename = "IDS")]
    ids: [String; 1],
    #[serde(rename = "CTXT")]
    context: ListenContextRecord,
}

#[derive(Serialize)]
struct MixRequest {
    /// A string, as the web player sends it.
    sng_id: String,
    start_with_input_track: bool,
}

/// A Track as the gateway describes it. Only the token is always read; the
/// rest is there when the gateway lists Tracks to play.
#[derive(Deserialize)]
struct TrackData {
    #[serde(rename = "TRACK_TOKEN")]
    track_token: Option<String>,
    #[serde(rename = "SNG_ID")]
    id: Option<String>,
    #[serde(rename = "SNG_TITLE")]
    title: Option<String>,
    #[serde(rename = "ART_NAME")]
    artist: Option<String>,
    #[serde(rename = "ALB_TITLE")]
    album: Option<String>,
    #[serde(rename = "ALB_PICTURE")]
    cover: Option<String>,
    /// Seconds, as a string.
    #[serde(rename = "DURATION")]
    duration: Option<String>,
    /// Only Mix Tracks have one.
    #[serde(rename = "__PAYLOAD__")]
    payload: Option<serde_json::Map<String, serde_json::Value>>,
    /// Empty when Deezer does not serve the Track itself.
    #[serde(rename = "RIGHTS")]
    rights: Option<serde_json::Map<String, serde_json::Value>>,
    /// The Track Deezer serves in its place when it does not serve this one.
    #[serde(rename = "FALLBACK")]
    fallback: Option<Box<TrackData>>,
}

impl TrackData {
    /// Whether Deezer serves this Track itself, as the web player decides:
    /// neither `STATUS` nor an empty `MEDIA` tells. A Track described
    /// without its rights is taken to be served.
    fn available(&self) -> bool {
        self.rights.as_ref().is_none_or(|rights| {
            rights
                .iter()
                .any(|(name, value)| name.ends_with("_AVAILABLE") && value.as_bool() == Some(true))
        })
    }

    fn into_track(self) -> Result<Track, LoadError> {
        let playable = self.available() || self.fallback.is_some();
        let changed = || LoadError::Changed("a Track is not described as expected".to_owned());
        let (Some(id), Some(title), Some(artist), Some(album), Some(duration)) =
            (self.id, self.title, self.artist, self.album, self.duration)
        else {
            return Err(changed());
        };
        Ok(Track {
            id: TrackId(id.parse().map_err(|_| changed())?),
            title,
            artist,
            album,
            duration: Duration::from_secs(duration.parse().map_err(|_| changed())?),
            playable,
            cover: self.cover.as_deref().and_then(CoverId::new),
            mix_payload: self.payload.map(MixPayload),
        })
    }
}

#[derive(Deserialize)]
struct UserData {
    #[serde(rename = "USER")]
    user: UserRecord,
    #[serde(rename = "checkForm")]
    api_token: String,
}

#[derive(Deserialize)]
struct UserRecord {
    #[serde(rename = "USER_ID")]
    id: u64,
    #[serde(rename = "OPTIONS")]
    options: OptionsRecord,
}

#[derive(Deserialize)]
struct OptionsRecord {
    ads_audio: bool,
    streaming_group: String,
    /// Absent for a visitor who is not signed in.
    #[serde(default)]
    license_token: String,
}

impl UserData {
    fn sign_in(self, arl: Arl, sid: Option<String>) -> Result<Session, SignInError> {
        // An unknown ARL is not an error to Deezer: it answers as for a
        // visitor who is not signed in, whose id is 0.
        if self.user.id == 0 {
            return Err(SignInError::Rejected);
        }
        // Offer names are localised, so the options that come with a free
        // offer are what tells it apart.
        if self.user.options.ads_audio || self.user.options.streaming_group == "ads" {
            return Err(SignInError::FreeAccount);
        }
        Ok(Session {
            arl,
            sid,
            api_token: self.api_token,
            license_token: self.user.options.license_token,
            user_id: self.user.id,
        })
    }
}
