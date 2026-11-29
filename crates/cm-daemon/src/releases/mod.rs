//! GitHub Releases, where new versions of the app and the Linux base image are published
//! (`docs/release.md`). Everything read there is a document signed with the offline release
//! key, verified with the keys built into the app before anything is used; GitHub is trusted
//! for availability only.
//!
//! The repository is fixed when the app is built (`CM_BUILD_UPDATE_REPO`, `owner/name`). A
//! build without one never looks for updates of the app, so a development build can't replace
//! itself with an official one; it still installs the Linux image the official repository
//! publishes for the pinned version.

mod client;

use std::fmt;
use std::sync::Arc;

use url::Url;

pub(crate) use self::client::{FetchError, ReleaseClient};
use crate::auth::{KeyError, SigningKeys};

const BUILD_REPOSITORY: Option<&str> = option_env!("CM_BUILD_UPDATE_REPO");
/// Non-empty only in builds that look for updates. Updates follow the mark, so it is in every
/// program that has them; `release.sh` refuses a release without it.
static APP_UPDATES_MARK: &str = match BUILD_REPOSITORY {
    Some(_) => "cm-build: app updates from GitHub Releases",
    None => "",
};
/// Where official builds and the Linux image are published.
const OFFICIAL_REPOSITORY: &str = "zoefix/claude-manager";
/// Keys releases are signed with, offline; never the account server's keys.
const BUILD_RELEASE_KEYS: Option<&str> = option_env!("CM_BUILD_RELEASE_KEYS");
/// The release key (`~/.local/share/claude-manager-release/updates`), used unless the build
/// names others.
const RELEASE_KEYS: &str = "7511a75dd153c3c2 9zL2jEv3IazRnlSrIBKdSr_fyRxDOZwCgaphVxUnYB0";
const SITE: &str = "https://github.com/";
/// Where `github.com` sends release downloads to.
const ASSET_ORIGINS: &[&str] = &[
    "https://release-assets.githubusercontent.com/",
    "https://objects.githubusercontent.com/",
];

#[derive(Debug, thiserror::Error)]
pub enum ReleaseConfigError {
    #[error("the release site must be an HTTPS origin, or HTTP on a loopback address")]
    Origin,
    #[error("the release repository must be `owner/name`")]
    Repository,
    #[error(transparent)]
    Keys(#[from] KeyError),
}

/// Where releases are published, and the keys they are signed with.
#[derive(Clone)]
pub struct ReleaseConfig {
    /// `https://github.com/`; a loopback stand-in in tests.
    site: Url,
    /// `owner/name`; `None`: nothing is fetched from the release site at all.
    repository: Option<String>,
    /// Whether the app looks for newer versions of itself there.
    app_updates: bool,
    /// Where the site may redirect downloads to.
    asset_origins: Vec<Url>,
    keys: Arc<SigningKeys>,
}

impl fmt::Debug for ReleaseConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReleaseConfig")
            .field("site", &self.site.as_str())
            .field("repository", &self.repository)
            .field("app_updates", &self.app_updates)
            .field("keys", &self.keys.ids())
            .finish_non_exhaustive()
    }
}

impl Default for ReleaseConfig {
    fn default() -> Self {
        Self::built_in().expect("this build's release configuration is valid")
    }
}

impl ReleaseConfig {
    /// What this build was made with.
    pub fn built_in() -> Result<Self, ReleaseConfigError> {
        let keys = SigningKeys::parse(BUILD_RELEASE_KEYS.unwrap_or(RELEASE_KEYS))?;
        let mut config = Self::new(SITE, BUILD_REPOSITORY.unwrap_or(OFFICIAL_REPOSITORY), keys)?
            .with_asset_origins(ASSET_ORIGINS)?;
        config.app_updates = !std::hint::black_box(APP_UPDATES_MARK).is_empty();
        Ok(config)
    }

    /// Nothing comes from a release site: for tests of other features.
    pub fn disabled() -> Self {
        Self {
            site: Url::parse(SITE).expect("the release site is an origin"),
            repository: None,
            app_updates: false,
            asset_origins: Vec::new(),
            keys: Arc::new(SigningKeys::default()),
        }
    }

    /// `repository` on `site`, looked at for updates of the app too; tests use a local site.
    pub fn new(
        site: &str,
        repository: &str,
        keys: SigningKeys,
    ) -> Result<Self, ReleaseConfigError> {
        if !is_repository(repository) {
            return Err(ReleaseConfigError::Repository);
        }
        Ok(Self {
            site: origin(site)?,
            repository: Some(repository.to_owned()),
            app_updates: true,
            asset_origins: Vec::new(),
            keys: Arc::new(keys),
        })
    }

    /// The origins the site may redirect downloads to.
    pub fn with_asset_origins(mut self, origins: &[&str]) -> Result<Self, ReleaseConfigError> {
        self.asset_origins = origins
            .iter()
            .map(|text| origin(text))
            .collect::<Result<_, _>>()?;
        Ok(self)
    }

    pub(crate) fn keys(&self) -> &SigningKeys {
        &self.keys
    }

    /// Whether the app looks for newer versions of itself.
    pub(crate) fn has_app_updates(&self) -> bool {
        self.app_updates && self.repository.is_some()
    }

    /// The signed pointer to the newest release of the app for `platform`.
    pub(crate) fn latest_url(&self, platform: &str) -> Option<Url> {
        let repository = self.repository.as_ref().filter(|_| self.app_updates)?;
        self.site
            .join(&format!(
                "{repository}/releases/latest/download/latest-{platform}.json"
            ))
            .ok()
    }

    /// Where the release tagged `tag` keeps its file `name`.
    pub(crate) fn download_url(&self, tag: &str, name: &str) -> Option<Url> {
        let repository = self.repository.as_ref()?;
        self.site
            .join(&format!("{repository}/releases/download/{tag}/{name}"))
            .ok()
    }

    /// The site and the origins it may redirect to: nothing else is ever fetched.
    pub(crate) fn origins(&self) -> Vec<Url> {
        std::iter::once(self.site.clone())
            .chain(self.asset_origins.iter().cloned())
            .collect()
    }

    /// A client for the release site: redirects only to [`Self::origins`], through the
    /// system's proxy when one is set.
    pub(crate) fn client(&self) -> Result<ReleaseClient, FetchError> {
        ReleaseClient::new(self.origins(), is_loopback(&self.site))
    }
}

fn is_repository(text: &str) -> bool {
    let mut parts = text.split('/');
    let is_part = |part: Option<&str>| {
        part.is_some_and(|part| {
            (1..=100).contains(&part.len())
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
    };
    is_part(parts.next()) && is_part(parts.next()) && parts.next().is_none()
}

fn origin(text: &str) -> Result<Url, ReleaseConfigError> {
    let url = Url::parse(text.trim()).map_err(|_| ReleaseConfigError::Origin)?;
    let is_origin = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.path() == "/"
        && url.host().is_some();
    match url.scheme() {
        "https" if is_origin => Ok(url),
        "http" if is_origin && is_loopback(&url) => Ok(url),
        _ => Err(ReleaseConfigError::Origin),
    }
}

/// Literal loopback addresses and `localhost`, which tests use and no proxy should see.
pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

/// Whether `url` lies on one of `origins` (same scheme, host and port), without credentials.
pub(crate) fn is_on(url: &Url, origins: &[Url]) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && origins.iter().any(|origin| {
            origin.scheme() == url.scheme()
                && origin.host() == url.host()
                && origin.port_or_known_default() == url.port_or_known_default()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_configuration_is_valid() {
        let config = ReleaseConfig::built_in().unwrap();
        assert_eq!(config.has_app_updates(), BUILD_REPOSITORY.is_some());
        assert_eq!(APP_UPDATES_MARK.is_empty(), BUILD_REPOSITORY.is_none());
        if BUILD_RELEASE_KEYS.is_none() {
            assert_eq!(config.keys().ids(), ["7511a75dd153c3c2"]);
        }
        let repository = BUILD_REPOSITORY.unwrap_or(OFFICIAL_REPOSITORY);
        assert_eq!(
            config
                .download_url("linux-image-20261021-2638", "a.tar.xz")
                .unwrap()
                .as_str(),
            format!(
                "https://github.com/{repository}/releases/download/linux-image-20261021-2638/a.tar.xz"
            )
        );
        assert_eq!(config.origins().len(), 3);
        assert!(!ReleaseConfig::disabled().has_app_updates());
        assert_eq!(ReleaseConfig::disabled().download_url("v1.0.0", "a"), None);
    }

    #[test]
    fn builds_the_addresses_of_one_repository() {
        let config =
            ReleaseConfig::new("https://github.com", "owner/repo", SigningKeys::default()).unwrap();
        assert_eq!(
            config.latest_url("macos-arm64").unwrap().as_str(),
            "https://github.com/owner/repo/releases/latest/download/latest-macos-arm64.json"
        );
        assert_eq!(
            config
                .download_url("v0.2.0", "Claude-Manager-0.2.0-macos-arm64.zip")
                .unwrap()
                .as_str(),
            "https://github.com/owner/repo/releases/download/v0.2.0/Claude-Manager-0.2.0-macos-arm64.zip"
        );
    }

    #[test]
    fn refuses_odd_sites_and_repositories() {
        let keys = SigningKeys::default;
        for site in [
            "http://github.com",
            "https://github.com/owner",
            "https://user@github.com",
            "https://github.com/?a=1",
            "ftp://github.com",
            "http://10.0.0.1:8080",
        ] {
            assert!(
                ReleaseConfig::new(site, "owner/repo", keys()).is_err(),
                "{site}"
            );
        }
        assert!(ReleaseConfig::new("http://127.0.0.1:9000", "owner/repo", keys()).is_ok());
        for repository in [
            "owner",
            "owner/repo/x",
            "/repo",
            "owner/",
            "../repo",
            "owner/.git",
            "a b/c",
        ] {
            assert!(
                ReleaseConfig::new("https://github.com", repository, keys()).is_err(),
                "{repository}"
            );
        }
    }

    #[test]
    fn origins_match_exactly() {
        let origins = [Url::parse("https://github.com/").unwrap()];
        let on = |text: &str| is_on(&Url::parse(text).unwrap(), &origins);
        assert!(on("https://github.com/a/b"));
        assert!(on("https://GITHUB.com:443/a"));
        assert!(!on("http://github.com/a"));
        assert!(!on("https://github.com:8443/a"));
        assert!(!on("https://api.github.com/a"));
        assert!(!on("https://user@github.com/a"));
        assert!(!on("https://github.com.evil.example/a"));
    }
}
