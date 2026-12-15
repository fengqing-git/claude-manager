//! Licenses (`docs/app-store.md`〈授權〉): fetched, checked with the server's keys and noted.
//! Nothing stops a plugin over a license, a missing one or one that expired.

use cm_proto::ApiError;

use super::document::License;
use super::server::{About, invalid};
use super::text::is_slug;
use super::{AppStore, saved};
use crate::auth::client::Call;
use crate::auth::signed::Signed;

/// A license's payload in characters; it names one person, one plugin and a few features.
const MAX_CHARS: usize = 64 * 1024;
const ANSWER_LIMIT: usize = 128 * 1024;

impl AppStore {
    /// Fetches the person's license for a plugin, checks it with the server's keys and keeps it
    /// beside the others under `<data>/store/licenses`.
    #[allow(dead_code, reason = "installing and updating calls it")]
    pub(crate) async fn license(&self, slug: &str) -> Result<License, ApiError> {
        if !is_slug(slug) {
            return Err(invalid("slug"));
        }
        let call = Call::get(format!("/v1/store/plugins/{slug}/license")).limit(ANSWER_LIMIT);
        let bytes = self.ask(call, About::plugin(slug)).await?;
        let keys = self
            .auth
            .server_keys()
            .ok_or_else(|| ApiError::invalid_request("this daemon has no account server"))?;
        let envelope: Signed = serde_json::from_slice(&bytes)
            .map_err(|_| ApiError::internal("the store's license was not understood"))?;
        let license: License = envelope
            .open_strict(keys, b"", MAX_CHARS)
            .map_err(|error| {
                tracing::warn!(%error, slug, "the store's license did not verify");
                ApiError::internal("the store's license did not verify")
            })?;
        tracing::info!(
            slug,
            plugin = %license.plugin,
            features = ?license.features,
            expires = %license.exp,
            "checked the license of a plugin"
        );
        saved::write(
            self.data_dir.join("licenses").join(format!("{slug}.json")),
            &envelope,
        )
        .await;
        Ok(license)
    }
}
