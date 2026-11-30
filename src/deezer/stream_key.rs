//! The key that media streams are encrypted with (ADR 0002, guardrail 1).
//! It is never in the repository: only its fingerprint is.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use super::{Error, LoadError};

/// SHA-256 of the key Deezer's web player decrypts streams with.
const PRODUCTION_FINGERPRINT: &str =
    "344c298a78853048c64a104b5265badf0fbe6fdab047670bb5889bf742cbdaf0";

/// The stream key, once it has matched the expected fingerprint. Like the
/// ARL it never reaches the screen or a log: no `Display`, redacted `Debug`.
#[derive(Clone)]
pub struct StreamKey([u8; 16]);

impl StreamKey {
    /// `None` unless `bytes` is the key whose fingerprint is `expected`.
    pub fn verified(bytes: &[u8], expected: &KeyFingerprint) -> Option<Self> {
        let key: [u8; 16] = bytes.try_into().ok()?;
        (Sha256::digest(key).as_slice() == expected.0).then_some(Self(key))
    }

    pub(super) fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Debug for StreamKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("StreamKey(<redacted>)")
    }
}

/// The SHA-256 a stream key must have to be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFingerprint([u8; 32]);

impl KeyFingerprint {
    /// The fingerprint of Deezer's key.
    pub fn production() -> Self {
        Self::from_hex(PRODUCTION_FINGERPRINT).expect("the production fingerprint is well-formed")
    }

    /// `None` unless `hex` is 64 hexadecimal digits.
    pub fn from_hex(hex: &str) -> Option<Self> {
        if hex.len() != 64 || !hex.is_ascii() {
            return None;
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(Self(bytes))
    }
}

/// Where the stream key is retrieved from at runtime. Injected so that tests
/// hand out a test key instead of fetching Deezer's web player.
pub trait KeySource: Send + Sync {
    /// The key as found, not yet checked against the fingerprint.
    fn fetch(&self) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, KeySourceError>> + Send>>;
}

/// Why the key could not be retrieved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySourceError {
    reason: String,
    /// The source could not be reached, so it may well still have the key.
    unreachable: bool,
}

impl KeySourceError {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            unreachable: false,
        }
    }

    /// The source could not be reached for lack of network.
    pub fn unreachable(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            unreachable: true,
        }
    }
}

impl fmt::Display for KeySourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.reason)
    }
}

/// No usable stream key: neither the web player nor the configuration gave
/// one matching the fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError {
    /// Why the key from the web player could not be used.
    pub retrieval: String,
    pub configured: ConfiguredKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfiguredKey {
    Absent,
    /// There is one, but it does not match the fingerprint either.
    Mismatched,
}

/// The stream key, retrieved once and then kept in memory only.
pub struct StreamKeys {
    source: Arc<dyn KeySource>,
    fingerprint: KeyFingerprint,
    configured: Option<String>,
    resolved: Arc<Mutex<Option<StreamKey>>>,
}

impl StreamKeys {
    /// `configured` is the fallback key from the Listener's configuration.
    pub fn new(
        source: Box<dyn KeySource>,
        fingerprint: KeyFingerprint,
        configured: Option<String>,
    ) -> Self {
        Self {
            source: Arc::from(source),
            fingerprint,
            configured,
            resolved: Arc::new(Mutex::new(None)),
        }
    }

    /// The key, if it has already been retrieved.
    pub(super) fn cached(&self) -> Option<StreamKey> {
        self.resolved
            .lock()
            .expect("stream key lock poisoned")
            .clone()
    }

    /// The web player's key, or else the configured one, whichever matches
    /// the fingerprint first.
    pub(super) fn resolve(
        &self,
    ) -> impl Future<Output = Result<StreamKey, LoadError>> + Send + 'static {
        let cached = self.cached();
        let fetch = cached.is_none().then(|| self.source.fetch());
        let fingerprint = self.fingerprint.clone();
        let configured = self.configured.clone();
        let resolved = self.resolved.clone();
        async move {
            let Some(fetch) = fetch else {
                return Ok(cached.expect("fetched only when nothing is cached"));
            };
            let retrieval = match fetch.await {
                Ok(bytes) => StreamKey::verified(&bytes, &fingerprint).ok_or_else(|| {
                    KeySourceError::new("the key found does not match the expected fingerprint")
                }),
                Err(error) => Err(error),
            };
            let key = match retrieval {
                Ok(key) => key,
                Err(retrieval) => {
                    let configured = match configured {
                        None => Err(ConfiguredKey::Absent),
                        Some(configured) => {
                            StreamKey::verified(configured.as_bytes(), &fingerprint)
                                .ok_or(ConfiguredKey::Mismatched)
                        }
                    };
                    match configured {
                        Ok(key) => key,
                        // Nothing says Deezer changed anything: the web
                        // player is asked again once it can be reached.
                        Err(_) if retrieval.unreachable => {
                            return Err(LoadError::Failed(Error::Unreachable(retrieval.reason)));
                        }
                        Err(configured) => {
                            return Err(LoadError::NoKey(KeyError {
                                retrieval: retrieval.reason,
                                configured,
                            }));
                        }
                    }
                }
            };
            *resolved.lock().expect("stream key lock poisoned") = Some(key.clone());
            Ok(key)
        }
    }
}

/// Retrieves the key from Deezer's web player: a page links the player's
/// script bundle, which holds the key as two byte arrays.
pub struct WebPlayer {
    http: reqwest::Client,
    page_url: String,
}

impl WebPlayer {
    /// `private_api` is the web player's base URL, as in `Endpoints`.
    pub fn new(private_api: &str) -> Self {
        Self {
            http: super::http_client(),
            page_url: format!("{private_api}/en/channels/explore"),
        }
    }
}

impl KeySource for WebPlayer {
    fn fetch(&self) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, KeySourceError>> + Send>> {
        let http = self.http.clone();
        let page = self.http.get(&self.page_url);
        Box::pin(async move {
            let page = fetch_text(page).await?;
            let bundle_url = bundle_url(&page)
                .ok_or_else(|| KeySourceError::new("the web player's script was not found"))?;
            let bundle = fetch_text(http.get(bundle_url)).await?;
            key_from_bundle(&bundle).map(Vec::from).ok_or_else(|| {
                KeySourceError::new("the key was not found in the web player's script")
            })
        })
    }
}

async fn fetch_text(request: reqwest::RequestBuilder) -> Result<String, KeySourceError> {
    let fetch = async { request.send().await?.error_for_status()?.text().await };
    fetch.await.map_err(|error| {
        let reason = format!("the web player is unreachable: {error}");
        if super::is_network_loss(&error) {
            KeySourceError::unreachable(reason)
        } else {
            KeySourceError::new(reason)
        }
    })
}

/// The URL of the web player's main script, `.../app-web.<hash>.js`.
fn bundle_url(page: &str) -> Option<&str> {
    page.split(['"', '\''])
        .find(|quoted| quoted.contains("/app-web") && quoted.ends_with(".js"))
}

/// The key in the web player's script: two URL-encoded arrays of eight
/// bytes, each reversed, then interleaved.
pub fn key_from_bundle(bundle: &str) -> Option<[u8; 16]> {
    let arrays: Vec<[u8; 8]> = bundle
        .split("%5B")
        .skip(1)
        .filter_map(|after| byte_array(after.split("%5D").next()?))
        .collect();
    let [first, second] = arrays.as_slice() else {
        return None;
    };
    Some(std::array::from_fn(|index| {
        let source = if index % 2 == 0 { first } else { second };
        source[7 - index / 2]
    }))
}

/// `0x61%2C0x62...`: exactly eight bytes, or `None`.
fn byte_array(text: &str) -> Option<[u8; 8]> {
    let bytes: Vec<u8> = text
        .split("%2C")
        .map(|byte| u8::from_str_radix(byte.strip_prefix("0x")?, 16).ok())
        .collect::<Option<_>>()?;
    bytes.try_into().ok()
}
