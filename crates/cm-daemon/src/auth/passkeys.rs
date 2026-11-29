//! The signed-in person's passkeys (listed, removed, and added in the browser through a
//! one-time page) and the GitHub and Google accounts they signed in with. What the server
//! sends is bounded and checked before clients see it.

use cm_proto::{ApiError, BrowserLink, IdentityProvider, LinkedIdentity, Passkey, PasskeyTarget};
use jiff::Timestamp;
use serde::Deserialize;
use url::Url;

use super::Auth;
use super::client::Call;

/// More than anyone keeps; the rest of a longer list is left out.
const MAX_LISTED: usize = 100;
const MAX_NAME: usize = 100;
const MAX_ID: usize = 128;
const MAX_EMAIL: usize = 254;
/// Lists of that many entries stay well below this.
const MAX_ANSWER: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePasskey {
    id: String,
    #[serde(default)]
    name: String,
    created_at: Timestamp,
    #[serde(default)]
    last_used_at: Option<Timestamp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireIdentity {
    provider: WireProvider,
    #[serde(default)]
    email: String,
    created_at: Timestamp,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum WireProvider {
    Github,
    Google,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Ticket {
    url: String,
}

impl Auth {
    pub(crate) async fn passkeys(&self) -> Result<Vec<Passkey>, ApiError> {
        let call = Call::get("/v1/me/passkeys").limit(MAX_ANSWER);
        let listed: Vec<WirePasskey> = self.remote()?.authed(call).await?;
        Ok(listed
            .into_iter()
            .filter(|passkey| is_plain_id(&passkey.id))
            .take(MAX_LISTED)
            .map(|passkey| Passkey {
                id: passkey.id,
                name: plain_text(&passkey.name, MAX_NAME),
                created_at: passkey.created_at,
                last_used_at: passkey.last_used_at,
            })
            .collect())
    }

    pub(crate) async fn remove_passkey(&self, params: PasskeyTarget) -> Result<(), ApiError> {
        if !is_plain_id(&params.id) {
            return Err(ApiError::invalid_request("not a passkey id"));
        }
        let call = Call::delete(format!("/v1/me/passkeys/{}", params.id));
        self.remote()?.authed_answer(call).await.map(drop)
    }

    /// A one-time page on the account server that adds a passkey in the browser.
    pub(crate) async fn add_passkey(&self) -> Result<BrowserLink, ApiError> {
        let remote = self.remote()?;
        let call = Call::post("/v1/me/passkeys/ticket", &serde_json::json!({})).limit(MAX_ANSWER);
        let ticket: Ticket = remote.authed(call).await?;
        let url = server_page(remote.http.config().url(), &ticket.url).ok_or_else(|| {
            tracing::warn!("the account server's passkey page is not on its own address");
            ApiError::internal("the account server's answer was not understood")
        })?;
        Ok(BrowserLink { url: url.into() })
    }

    pub(crate) async fn identities(&self) -> Result<Vec<LinkedIdentity>, ApiError> {
        let call = Call::get("/v1/me/identities").limit(MAX_ANSWER);
        let listed: Vec<WireIdentity> = self.remote()?.authed(call).await?;
        Ok(listed
            .into_iter()
            .filter_map(|identity| {
                let provider = match identity.provider {
                    WireProvider::Github => IdentityProvider::Github,
                    WireProvider::Google => IdentityProvider::Google,
                    WireProvider::Other => return None,
                };
                Some(LinkedIdentity {
                    provider,
                    email: plain_text(&identity.email, MAX_EMAIL),
                    created_at: identity.created_at,
                })
            })
            .take(MAX_LISTED)
            .collect())
    }
}

/// `page` (absolute, or relative to the server) when it is on the server's own origin; the
/// app opens it in the browser, so nothing else may get through.
fn server_page(server: &Url, page: &str) -> Option<Url> {
    if page.len() > 2048 {
        return None;
    }
    let url = server.join(page).ok()?;
    let is_same_origin = url.scheme() == server.scheme()
        && url.host() == server.host()
        && url.port_or_known_default() == server.port_or_known_default();
    (is_same_origin && url.username().is_empty() && url.password().is_none()).then_some(url)
}

/// Ids go into a path: nothing that could change it.
fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// One line of at most `limit` characters.
fn plain_text(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passkey_pages_stay_on_the_server() {
        let server = Url::parse("https://cmc.moe/").unwrap();
        assert_eq!(
            server_page(&server, "https://cmc.moe/passkeys/new?ticket=abc")
                .unwrap()
                .as_str(),
            "https://cmc.moe/passkeys/new?ticket=abc"
        );
        assert_eq!(
            server_page(&server, "/passkeys/new?ticket=abc")
                .unwrap()
                .as_str(),
            "https://cmc.moe/passkeys/new?ticket=abc"
        );
        for elsewhere in [
            "https://evil.example/passkeys",
            "http://cmc.moe/passkeys",
            "https://cmc.moe:8443/passkeys",
            "https://user@cmc.moe/passkeys",
            "//evil.example/x",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert!(server_page(&server, elsewhere).is_none(), "{elsewhere}");
        }
        let local = Url::parse("http://127.0.0.1:5000/").unwrap();
        assert!(server_page(&local, "http://127.0.0.1:5000/passkeys/new").is_some());
        assert!(server_page(&local, "http://127.0.0.1:5001/passkeys/new").is_none());
    }

    #[test]
    fn what_the_server_lists_is_plain() {
        assert!(is_plain_id("pk_3f2a-11"));
        assert!(!is_plain_id("../me"));
        assert!(!is_plain_id(""));
        assert!(!is_plain_id(&"a".repeat(MAX_ID + 1)));
        assert_eq!(plain_text("  My\nMac  ", MAX_NAME), "MyMac");
        assert_eq!(
            plain_text(&"é".repeat(300), MAX_NAME).chars().count(),
            MAX_NAME
        );
    }
}
