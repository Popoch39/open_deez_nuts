//! Deezer's private web API: the internal gateway its web player talks to
//! (ADR 0002). Only for what the public API cannot do.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use super::{Arl, Error, LoadError, Session, SignInError, Track};

pub struct PrivateApi {
    http: reqwest::Client,
    base_url: String,
}

impl PrivateApi {
    pub fn new(base_url: String) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url,
        }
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

    /// The track token the media service wants for Track `track_id`.
    pub fn track_token(
        &self,
        session: &Session,
        track_id: u64,
    ) -> impl Future<Output = Result<String, LoadError>> + Send + 'static {
        let request = self
            .gateway("song.getListData", &session.api_token)
            .header(COOKIE, session.cookie())
            .json(&ListDataRequest {
                sng_ids: [track_id],
            });
        async move {
            let response: GatewayReply<ListData> =
                request.send().await?.error_for_status()?.json().await?;
            let list = response.into_results()?;
            let track = list.data.into_iter().next().ok_or_else(|| {
                LoadError::Unavailable("Deezer has no media for this Track.".to_owned())
            })?;
            track
                .track_token
                .ok_or_else(|| LoadError::Changed("the Track's data has no track token".to_owned()))
        }
    }

    /// The Tracks of a Mix seeded by Track `seed_id`, in the order Deezer
    /// suggests them.
    pub fn mix(
        &self,
        session: &Session,
        seed_id: u64,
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
    fn into_results(self) -> Result<T, LoadError> {
        match self.error {
            GatewayError::List(errors) if errors.is_empty() => {}
            GatewayError::List(_) => {
                return Err(LoadError::Unavailable(
                    "Deezer refused the request.".to_owned(),
                ));
            }
            GatewayError::Codes(errors) if errors.contains_key(SESSION_REFUSED) => {
                return Err(LoadError::SessionExpired);
            }
            GatewayError::Codes(errors) => {
                let errors: Vec<String> = errors
                    .into_iter()
                    .map(|(code, message)| format!("{code}: {message}"))
                    .collect();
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
struct ListDataRequest {
    sng_ids: [u64; 1],
}

#[derive(Deserialize)]
struct ListData {
    data: Vec<TrackData>,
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
    /// Seconds, as a string.
    #[serde(rename = "DURATION")]
    duration: Option<String>,
}

impl TrackData {
    fn into_track(self) -> Result<Track, LoadError> {
        let changed =
            || LoadError::Changed("a Track of a Mix is not described as expected".to_owned());
        let (Some(id), Some(title), Some(artist), Some(album), Some(duration)) =
            (self.id, self.title, self.artist, self.album, self.duration)
        else {
            return Err(changed());
        };
        Ok(Track {
            id: id.parse().map_err(|_| changed())?,
            title,
            artist,
            album,
            duration: Duration::from_secs(duration.parse().map_err(|_| changed())?),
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
        })
    }
}
