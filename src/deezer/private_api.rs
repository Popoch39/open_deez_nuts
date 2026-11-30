//! Deezer's private web API: the internal gateway its web player talks to
//! (ADR 0002). Only for what the public API cannot do.

use std::future::Future;

use reqwest::header::{CONTENT_TYPE, COOKIE};
use serde::Deserialize;

use super::{Arl, Error, SignInError};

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
    ) -> impl Future<Output = Result<(), SignInError>> + Send + 'static {
        // The account call is the one that hands out the API token, so it
        // is sent without one.
        let request = self
            .gateway("deezer.getUserData", "")
            .header(COOKIE, format!("arl={}", arl.expose()))
            .header(CONTENT_TYPE, "application/json")
            .body("{}");
        async move {
            let response = async {
                let response: GatewayResponse<UserData> =
                    request.send().await?.error_for_status()?.json().await?;
                Ok::<_, Error>(response.results)
            };
            response.await.map_err(SignInError::Failed)?.sign_in()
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

#[derive(Deserialize)]
struct GatewayResponse<T> {
    results: T,
}

#[derive(Deserialize)]
struct UserData {
    #[serde(rename = "USER")]
    user: UserRecord,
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
}

impl UserData {
    fn sign_in(self) -> Result<(), SignInError> {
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
        Ok(())
    }
}
