//! Deezer's image CDN, where the public API's Cover URLs point.

use std::future::Future;

use super::{CoverId, Error};

/// Big enough for a Cover filling the upper half of a large terminal, and
/// the size the public API's `cover_big` URLs name.
const COVER_SIZE: &str = "500x500-000000-80-0-0.jpg";

pub struct ImageCdn {
    http: reqwest::Client,
    base_url: String,
}

impl ImageCdn {
    pub fn new(base_url: String) -> Self {
        Self {
            http: super::http_client(),
            base_url,
        }
    }

    pub fn cover(
        &self,
        cover: &CoverId,
    ) -> impl Future<Output = Result<Vec<u8>, Error>> + Send + 'static {
        let request = self.http.get(format!(
            "{}/images/{}/{}/{COVER_SIZE}",
            self.base_url, cover.folder, cover.name
        ));
        async move {
            let response = request.send().await?.error_for_status()?;
            Ok(response.bytes().await?.to_vec())
        }
    }
}
