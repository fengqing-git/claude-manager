use std::path::PathBuf;
use std::sync::Arc;

use cm_model::Instance;
use cm_netstack::NetStack;
use cm_proto::{ApiError, BrowserUnavailableReason};
use cm_store::BrowserIdentity;
use url::Url;

pub(super) struct Launch {
    pub local: Option<super::local_services::LocalLaunch>,
    pub instance: Instance,
    pub profile: PathBuf,
    pub identity: BrowserIdentity,
    pub encryption_key: Option<cm_platform::BrowserEncryptionKey>,
    pub url: Url,
    pub network: Arc<NetStack>,
    pub location: Option<super::location::BrowserLocation>,
    /// The app's interface language; sent only to cores that can show the LAN notice.
    pub ui_language: Option<cm_model::Language>,
}

impl Launch {
    pub(super) fn validate_fingerprint(
        &self,
        maximum: u32,
    ) -> Result<(), BrowserUnavailableReason> {
        if !cm_store::is_supported_browser_fingerprint_version(self.identity.algorithm_version) {
            return Err(BrowserUnavailableReason::IdentityCorrupt);
        }
        if self.identity.algorithm_version > maximum {
            return Err(BrowserUnavailableReason::CoreInvalid);
        }
        Ok(())
    }

    pub(super) fn regional(
        &self,
    ) -> Result<super::regional::BrowserRegional, BrowserUnavailableReason> {
        super::regional::from_environment(&self.instance.environment).map_err(|error| {
            tracing::warn!(%error, "invalid account browser regional settings");
            BrowserUnavailableReason::IdentityCorrupt
        })
    }

    #[cfg(test)]
    pub(super) fn configuration(
        &self,
    ) -> Result<zeroize::Zeroizing<Vec<u8>>, BrowserUnavailableReason> {
        self.configuration_with_local(None)
    }

    #[cfg(test)]
    pub(super) fn configuration_with_local(
        &self,
        local: Option<&super::local_services::PolicySnapshot>,
    ) -> Result<zeroize::Zeroizing<Vec<u8>>, BrowserUnavailableReason> {
        self.configuration_with_crypto(
            local,
            cfg!(all(target_os = "macos", target_arch = "aarch64")),
            false,
        )
    }

    /// `lan_access`: the core understands the LAN notice and its `ui_language` field.
    pub(super) fn configuration_with_crypto(
        &self,
        local: Option<&super::local_services::PolicySnapshot>,
        profile_crypto: bool,
        lan_access: bool,
    ) -> Result<zeroize::Zeroizing<Vec<u8>>, BrowserUnavailableReason> {
        use cm_model::Color;
        use serde::Serialize;
        use std::fmt::Write;
        use zeroize::Zeroizing;

        if !self.profile.is_absolute()
            || self
                .profile
                .file_name()
                .is_none_or(|name| name != "browser")
            || self
                .profile
                .parent()
                .and_then(|path| path.file_name())
                .is_none_or(|name| name != self.instance.id.to_string().as_str())
        {
            return Err(BrowserUnavailableReason::CoreInvalid);
        }
        self.validate_fingerprint(cm_store::BROWSER_FINGERPRINT_VERSION)?;
        match (self.identity.encryption_version, &self.encryption_key) {
            (0, None) | (cm_store::BROWSER_ENCRYPTION_VERSION, Some(_)) => {}
            _ => return Err(BrowserUnavailableReason::IdentityCorrupt),
        }
        if !profile_crypto && self.identity.encryption_version != 0 {
            return Err(BrowserUnavailableReason::CoreInvalid);
        }
        if !self.network.has_proxy() {
            return Err(BrowserUnavailableReason::ProxyUnavailable);
        }
        if let Some(location) = &self.location {
            location.validate().map_err(|error| {
                tracing::warn!(%error, "invalid account browser location");
                BrowserUnavailableReason::IdentityCorrupt
            })?;
        }
        let regional = self.regional()?;
        #[derive(Serialize)]
        struct Encryption<'a> {
            version: u32,
            #[serde(skip_serializing_if = "Option::is_none")]
            key: Option<&'a str>,
        }
        #[derive(Serialize)]
        struct Configuration<'a> {
            #[serde(flatten)]
            local: Option<&'a super::local_services::PolicySnapshot>,
            v: u8,
            op: &'static str,
            account: String,
            name: &'a str,
            color: &'static str,
            algorithm: u32,
            seed: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            encryption: Option<Encryption<'a>>,
            url: &'a str,
            language: &'a str,
            timezone: &'a str,
            geo_latitude: Option<f64>,
            geo_longitude: Option<f64>,
            geo_accuracy: Option<f64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            ui_language: Option<&'static str>,
        }
        let mut seed = Zeroizing::new(String::with_capacity(64));
        for byte in self.identity.seed.iter() {
            write!(&mut *seed, "{byte:02x}")
                .map_err(|_| BrowserUnavailableReason::IdentityCorrupt)?;
        }
        let color = match self.instance.color {
            Color::Blue => "#5189ed",
            Color::Purple => "#a07ae8",
            Color::Pink => "#e37eab",
            Color::Orange => "#e8a06b",
            Color::Yellow => "#dfc168",
            Color::Green => "#73b68d",
            Color::Teal => "#65b7bb",
            Color::Graphite => "#9195a1",
        };
        let mut key = Zeroizing::new(String::with_capacity(64));
        if let Some(encryption_key) = &self.encryption_key {
            for byte in encryption_key.as_bytes() {
                write!(&mut *key, "{byte:02x}")
                    .map_err(|_| BrowserUnavailableReason::IdentityCorrupt)?;
            }
        }
        serde_json::to_vec(&Configuration {
            local,
            v: 1,
            op: "configure",
            account: self.instance.id.as_uuid().simple().to_string(),
            name: self.instance.name.as_str(),
            color,
            algorithm: self.identity.algorithm_version,
            seed: &seed,
            encryption: profile_crypto.then_some(Encryption {
                version: self.identity.encryption_version,
                key: self.encryption_key.as_ref().map(|_| key.as_str()),
            }),
            url: self.url.as_str(),
            language: &regional.language,
            timezone: &regional.timezone,
            geo_latitude: self.location.as_ref().map(|place| place.latitude),
            geo_longitude: self.location.as_ref().map(|place| place.longitude),
            geo_accuracy: self.location.as_ref().map(|place| place.accuracy),
            ui_language: self
                .ui_language
                .filter(|_| lan_access)
                .map(cm_model::Language::as_str),
        })
        .map(Zeroizing::new)
        .map_err(|_| BrowserUnavailableReason::CoreInvalid)
    }
}

#[async_trait::async_trait]
pub(super) trait Session: Send + Sync {
    async fn open(&mut self, url: Url) -> Result<(), ApiError>;
    async fn close(&mut self) -> Result<(), ApiError>;
    fn alive(&self) -> bool;
    fn devtools(&self) -> Option<Arc<super::devtools::Hub>> {
        None
    }
    /// Why the browser closed without being asked to, shown with its stopped status.
    fn closed_reason(&self) -> Option<ApiError> {
        None
    }
    /// The memory watch's notices for the user, once; the browsers publish them as events.
    fn take_memory_notices(&mut self) -> Option<tokio::sync::mpsc::Receiver<cm_proto::NoticeCode>> {
        None
    }
    #[cfg(test)]
    #[cfg_attr(windows, allow(dead_code))]
    fn break_network_ipc_for_test(&self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

pub(super) struct LaunchFailure {
    pub(super) reason: BrowserUnavailableReason,
    pub(super) retained: Option<Box<dyn Session>>,
}

impl From<BrowserUnavailableReason> for LaunchFailure {
    fn from(reason: BrowserUnavailableReason) -> Self {
        Self {
            reason,
            retained: None,
        }
    }
}

impl std::fmt::Debug for LaunchFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LaunchFailure")
            .field("reason", &self.reason)
            .field("retained", &self.retained.is_some())
            .finish()
    }
}

#[async_trait::async_trait]
pub(super) trait Runtime: Send + Sync {
    async fn availability(&self) -> Result<(), BrowserUnavailableReason>;
    async fn launch(&self, launch: Launch) -> Result<Box<dyn Session>, LaunchFailure>;
}

pub(super) struct Native;

#[async_trait::async_trait]
impl Runtime for Native {
    async fn availability(&self) -> Result<(), BrowserUnavailableReason> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        return super::native::availability().await;
        #[cfg(windows)]
        return super::native_windows::availability().await;
        #[cfg(not(any(all(target_os = "macos", target_arch = "aarch64"), windows)))]
        Err(BrowserUnavailableReason::UnsupportedPlatform)
    }

    async fn launch(&self, launch: Launch) -> Result<Box<dyn Session>, LaunchFailure> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        return super::native::launch(launch).await;
        #[cfg(windows)]
        return super::native_windows::launch(launch).await;
        #[cfg(not(any(all(target_os = "macos", target_arch = "aarch64"), windows)))]
        {
            let _ = launch;
            Err(BrowserUnavailableReason::UnsupportedPlatform.into())
        }
    }
}
