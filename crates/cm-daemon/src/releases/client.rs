//! Requests to the release site: redirects to its known origins only (at most five), the
//! bundled roots, and the system's proxy when one is set, since some people reach GitHub only
//! through one. What arrives is trusted only once its signature or digest checks out.

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use url::Url;

const MAX_REDIRECTS: usize = 5;

/// Why something could not be fetched.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum FetchError {
    /// 404: nothing is published there (yet).
    #[error("nothing is published there")]
    NotPublished,
    #[error("the release site is limiting requests")]
    RateLimited,
    /// No connection, a timeout, a broken connection, or the site's own failure.
    #[error("the release site could not be reached: {0}")]
    Unreachable(String),
    /// Any other answer, a redirect elsewhere, or more than was expected.
    #[error("the release site's answer was refused: {0}")]
    Refused(String),
}

pub(crate) struct ReleaseClient {
    http: reqwest::Client,
}

impl ReleaseClient {
    /// `origins`: where requests and redirects may go. `is_local`: a stand-in on this computer,
    /// reached over plain HTTP and never through a proxy.
    pub(super) fn new(origins: Vec<Url>, is_local: bool) -> Result<Self, FetchError> {
        let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| reqwest::Certificate::from_der(der))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| FetchError::Refused("the bundled roots are unreadable".into()))?;
        let redirects = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if super::is_on(attempt.url(), &origins) {
                attempt.follow()
            } else {
                attempt.error("redirected to an unexpected host")
            }
        });
        let mut builder = reqwest::Client::builder()
            .user_agent(format!("claude-manager/{}", cm_proto::VERSION))
            .redirect(redirects)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .tls_certs_only(roots)
            .https_only(!is_local);
        if is_local {
            builder = builder.no_proxy();
        }
        let http = builder
            .build()
            .map_err(|error| FetchError::Refused(describe(error)))?;
        Ok(Self { http })
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The whole answer, at most `limit` bytes.
    pub(crate) async fn fetch_small(&self, url: Url, limit: usize) -> Result<Vec<u8>, FetchError> {
        let mut response = self.http.get(url).send().await.map_err(failure)?;
        check_status(response.status(), response.headers())?;
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(FetchError::Refused("the answer is too large".into()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failure)? {
            if body.len() + chunk.len() > limit {
                return Err(FetchError::Refused("the answer is too large".into()));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

/// What a status other than success means.
pub(crate) fn check_status(status: StatusCode, headers: &HeaderMap) -> Result<(), FetchError> {
    let is_limited = || {
        headers.contains_key(RETRY_AFTER)
            || headers
                .get("x-ratelimit-remaining")
                .is_some_and(|value| value.as_bytes() == b"0")
    };
    match status {
        status if status.is_success() => Ok(()),
        StatusCode::NOT_FOUND => Err(FetchError::NotPublished),
        StatusCode::TOO_MANY_REQUESTS => Err(FetchError::RateLimited),
        StatusCode::FORBIDDEN if is_limited() => Err(FetchError::RateLimited),
        status if status.is_server_error() => {
            Err(FetchError::Unreachable(format!("it answered {status}")))
        }
        status => Err(FetchError::Refused(format!("it answered {status}"))),
    }
}

/// A failed request, by what it means for the person waiting.
pub(crate) fn failure(error: reqwest::Error) -> FetchError {
    if error.is_redirect() || error.is_builder() {
        FetchError::Refused(describe(error))
    } else {
        FetchError::Unreachable(describe(error))
    }
}

/// Without the address: a signed download address carries a token.
pub(crate) fn describe(error: reqwest::Error) -> String {
    crate::errors::Chain(&error.without_url()).to_string()
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    #[test]
    fn statuses_say_what_went_wrong() {
        let none = HeaderMap::new();
        assert_eq!(check_status(StatusCode::OK, &none), Ok(()));
        assert_eq!(
            check_status(StatusCode::NOT_FOUND, &none),
            Err(FetchError::NotPublished)
        );
        assert_eq!(
            check_status(StatusCode::TOO_MANY_REQUESTS, &none),
            Err(FetchError::RateLimited)
        );
        assert!(matches!(
            check_status(StatusCode::FORBIDDEN, &none),
            Err(FetchError::Refused(_))
        ));
        let mut limited = HeaderMap::new();
        limited.insert("x-ratelimit-remaining", HeaderValue::from_static("0"));
        assert_eq!(
            check_status(StatusCode::FORBIDDEN, &limited),
            Err(FetchError::RateLimited)
        );
        assert!(matches!(
            check_status(StatusCode::BAD_GATEWAY, &none),
            Err(FetchError::Unreachable(_))
        ));
        assert!(matches!(
            check_status(StatusCode::GONE, &none),
            Err(FetchError::Refused(_))
        ));
    }
}
