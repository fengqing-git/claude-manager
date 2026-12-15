//! Where the Claude Manager account server is and which keys it signs with.
//!
//! Both are fixed when the app is built (`CM_BUILD_SERVER_URL`, `CM_BUILD_SERVER_KEYS`, a key
//! list as `keys.rs` reads it). A build without a URL talks to the local development server
//! and trusts its key; a build that names a server trusts only the keys named with it.
//! Programs outside the installed app also read `CM_SERVER_URL` and a key file named by
//! `CM_SERVER_KEYS` (see `cm_platform::env_override`), so development builds can point at
//! another server.
//!
//! A server that moved keeps its former addresses here ([`FORMER_URLS`]): sign-ins made there
//! stay valid.
//!
//! Releases of the app and the Linux image are not the server's business: they come from the
//! release site, signed with keys of their own (`crate::releases`).

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use cm_platform::{EnvOverride, env_override};
use url::Url;

use super::Intervals;
use super::keys::{KeyError, SigningKeys};

/// Used when the build names no server.
pub(crate) const DEVELOPMENT_URL: &str = "http://127.0.0.1:58080";
/// The local development server's public key (`backend/.dev/signing-public.json`).
const DEVELOPMENT_KEYS: &str = "1427647942a6a4ea h1g4_sX4fmdxD27a-WLHpcNjoxVCYIrpVHodZBUWnuw";
const BUILD_URL: Option<&str> = option_env!("CM_BUILD_SERVER_URL");
const BUILD_KEYS: Option<&str> = option_env!("CM_BUILD_SERVER_KEYS");
/// Key files are a few lines; anything larger is not one.
const MAX_KEY_FILE: u64 = 64 * 1024;
/// Earlier addresses of the same server, by its current one. Apps up to 0.1.40 were built for
/// claude.hyo.moe; their sign-ins move to cmc.moe with the update.
const FORMER_URLS: &[(&str, &[&str])] = &[("https://cmc.moe/", &["https://claude.hyo.moe/"])];

#[derive(Debug, thiserror::Error)]
pub enum ServerConfigError {
    #[error("the account server URL is invalid")]
    Url(#[from] url::ParseError),
    #[error("the account server must use HTTPS unless it runs on this computer")]
    Insecure,
    #[error("the account server URL must be a plain origin without credentials, query or fragment")]
    NotAnOrigin,
    #[error(transparent)]
    Keys(#[from] KeyError),
    #[error("could not read the key file {path}")]
    KeyFile {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// The account server: its origin and the public keys its signatures must verify against.
#[derive(Clone)]
pub struct ServerConfig {
    url: Url,
    /// The same server under the addresses it had before `url`.
    former: Vec<Url>,
    keys: Arc<SigningKeys>,
    intervals: Intervals,
}

impl fmt::Debug for ServerConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServerConfig")
            .field("url", &self.url.as_str())
            .field(
                "former",
                &self.former.iter().map(Url::as_str).collect::<Vec<_>>(),
            )
            .field("keys", &self.keys.ids())
            .finish()
    }
}

impl ServerConfig {
    /// `url` must be HTTPS, or plain HTTP on a loopback address.
    pub fn new(url: &str, keys: SigningKeys) -> Result<Self, ServerConfigError> {
        let url = origin(url)?;
        Ok(Self {
            former: former_urls(&url),
            url,
            keys: Arc::new(keys),
            intervals: Intervals::default(),
        })
    }

    /// Other former addresses than [`FORMER_URLS`] names, for tests.
    pub fn with_former_urls(mut self, urls: &[&str]) -> Result<Self, ServerConfigError> {
        self.former = urls
            .iter()
            .map(|url| origin(url))
            .collect::<Result<_, _>>()?;
        Ok(self)
    }

    /// Other intervals than design's, for tests.
    #[must_use]
    pub fn with_intervals(mut self, intervals: Intervals) -> Self {
        self.intervals = intervals;
        self
    }

    pub(crate) fn intervals(&self) -> Intervals {
        self.intervals
    }

    /// What this build was made with.
    pub fn built_in() -> Result<Self, ServerConfigError> {
        let keys = match (BUILD_URL, BUILD_KEYS) {
            (_, Some(list)) => SigningKeys::parse(list)?,
            (None, None) => SigningKeys::parse(DEVELOPMENT_KEYS)?,
            (Some(_), None) => SigningKeys::default(),
        };
        Self::new(BUILD_URL.unwrap_or(DEVELOPMENT_URL), keys)
    }

    /// What this build was made with, adjusted by `CM_SERVER_URL` and `CM_SERVER_KEYS`
    /// outside the installed app.
    pub fn from_env() -> Result<Self, ServerConfigError> {
        let mut config = Self::built_in()?;
        if let Some(url) = env_override(EnvOverride::ServerUrl).filter(|url| !url.is_empty()) {
            config.url = origin(&url.to_string_lossy())?;
            config.former = former_urls(&config.url);
        }
        if let Some(path) = env_override(EnvOverride::ServerKeys).filter(|path| !path.is_empty()) {
            let extra = read_key_file(Path::new(&path))?;
            let mut keys = (*config.keys).clone();
            keys.extend(extra);
            config.keys = Arc::new(keys);
        }
        Ok(config)
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub(crate) fn keys(&self) -> &SigningKeys {
        &self.keys
    }

    /// `path` relative to the server's origin.
    pub(crate) fn endpoint(&self, path: &str) -> Url {
        let mut url = self.url.clone();
        url.set_path(path);
        url
    }

    /// The page with the Turnstile widget that the sign-in screens embed.
    pub(crate) fn turnstile_url(&self) -> Url {
        self.endpoint("/turnstile")
    }

    /// The origin as the app shows it, without a trailing slash.
    pub(crate) fn display_url(&self) -> String {
        self.url.as_str().trim_end_matches('/').to_owned()
    }

    /// Whether `server`, the origin something was kept for, is one this server had before.
    pub(crate) fn is_former(&self, server: &str) -> bool {
        Url::parse(server).is_ok_and(|server| {
            self.former
                .iter()
                .any(|former| same_origin(former, &server))
        })
    }
}

fn former_urls(url: &Url) -> Vec<Url> {
    FORMER_URLS
        .iter()
        .filter(|(current, _)| *current == url.as_str())
        .flat_map(|(_, former)| former.iter())
        .map(|former| Url::parse(former).expect("the former addresses are origins"))
        .collect()
}

fn same_origin(one: &Url, other: &Url) -> bool {
    one.scheme() == other.scheme()
        && one.host() == other.host()
        && one.port_or_known_default() == other.port_or_known_default()
}

/// The keys of a small key file, as `CM_SERVER_KEYS` and `CM_STORE_KEYS` name.
pub(crate) fn read_key_file(path: &Path) -> Result<SigningKeys, ServerConfigError> {
    let failed = |source| ServerConfigError::KeyFile {
        path: path.display().to_string(),
        source,
    };
    let metadata = std::fs::metadata(path).map_err(failed)?;
    if !metadata.is_file() || metadata.len() > MAX_KEY_FILE {
        return Err(failed(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a small regular file",
        )));
    }
    let text = std::fs::read_to_string(path).map_err(failed)?;
    Ok(SigningKeys::parse(&text)?)
}

fn origin(text: &str) -> Result<Url, ServerConfigError> {
    let url = Url::parse(text.trim())?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
        || url.host().is_none()
    {
        return Err(ServerConfigError::NotAnOrigin);
    }
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_loopback(&url) => Ok(url),
        _ => Err(ServerConfigError::Insecure),
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_and_local_http_origins_only() {
        for good in [
            "https://cm.example.com",
            "https://cm.example.com/",
            "http://127.0.0.1:58080",
            "http://localhost:58080/",
            "http://[::1]:58080",
        ] {
            assert!(origin(good).is_ok(), "{good}");
        }
        for (bad, insecure) in [
            ("http://cm.example.com", true),
            ("http://10.0.0.1:58080", true),
            ("ftp://cm.example.com", true),
            ("https://user:pw@cm.example.com", false),
            ("https://cm.example.com/api", false),
            ("https://cm.example.com/?a=1", false),
            ("https://cm.example.com/#x", false),
        ] {
            let error = origin(bad).unwrap_err();
            assert_eq!(
                matches!(error, ServerConfigError::Insecure),
                insecure,
                "{bad}: {error}"
            );
        }
    }

    #[test]
    fn builds_endpoints_on_the_origin() {
        let config = ServerConfig::new("http://127.0.0.1:58080/", SigningKeys::default()).unwrap();
        assert_eq!(
            config.endpoint("/v1/me").as_str(),
            "http://127.0.0.1:58080/v1/me"
        );
        assert_eq!(
            config.turnstile_url().as_str(),
            "http://127.0.0.1:58080/turnstile"
        );
        assert_eq!(config.display_url(), "http://127.0.0.1:58080");
    }

    #[test]
    fn the_production_server_keeps_its_former_address() {
        let config = ServerConfig::new("https://cmc.moe", SigningKeys::default()).unwrap();
        assert!(config.is_former("https://claude.hyo.moe/"));
        assert!(config.is_former("https://CLAUDE.hyo.moe:443"));
        assert!(!config.is_former("https://cmc.moe/"));
        assert!(!config.is_former("http://claude.hyo.moe/"));
        assert!(!config.is_former("https://hyo.moe/"));
        assert!(!config.is_former("not a url"));
        for (current, former) in FORMER_URLS {
            assert_eq!(origin(current).unwrap().as_str(), *current);
            for former in *former {
                assert_eq!(origin(former).unwrap().as_str(), *former);
            }
        }
        let elsewhere =
            ServerConfig::new("https://cm.example.com", SigningKeys::default()).unwrap();
        assert!(!elsewhere.is_former("https://claude.hyo.moe/"));
        let local = ServerConfig::new(DEVELOPMENT_URL, SigningKeys::default()).unwrap();
        assert!(!local.is_former("https://claude.hyo.moe/"));
    }

    #[test]
    fn tests_may_name_other_former_addresses() {
        let moved = ServerConfig::new("http://127.0.0.1:58080", SigningKeys::default())
            .unwrap()
            .with_former_urls(&["http://localhost:58080"])
            .unwrap();
        assert!(moved.is_former("http://localhost:58080/"));
        assert!(
            ServerConfig::new("http://127.0.0.1:58080", SigningKeys::default())
                .unwrap()
                .with_former_urls(&["http://cm.example.com"])
                .is_err()
        );
    }

    #[test]
    fn the_built_in_server_is_valid() {
        let config = ServerConfig::built_in().unwrap();
        assert!(!config.url().as_str().is_empty());
        if BUILD_URL.is_none() {
            assert_eq!(config.keys().ids(), ["1427647942a6a4ea"]);
        }
    }
}
