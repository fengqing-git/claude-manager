use cm_model::InstanceId;
use cm_platform::SecretStore;
use cm_store::Store;
use jiff::Timestamp;

use super::error::{ArchiveError, Result};
use super::format::{self, ArchivedCore, ArchivedProxy, Manifest};

pub(super) fn collect(
    store: &Store,
    secrets: &dyn SecretStore,
    id: InstanceId,
) -> Result<Manifest> {
    let instance = store
        .instance(id)?
        .ok_or(ArchiveError::Invalid("account does not exist"))?;
    // A company-managed account's proxy stays hidden wherever the copy goes, even while it
    // still uses the user's own one (its hidden copy failed so far).
    let is_managed = store.is_company_managed(id)?;
    let proxy = instance
        .proxy_id
        .map(|id| {
            let (mut proxy, is_hidden) = store
                .any_proxy(id)?
                .ok_or(ArchiveError::Invalid("proxy does not exist"))?;
            if is_hidden {
                // Only inside the password-encrypted copy does the real address travel.
                let hidden = crate::hidden_proxy::read(secrets, id)
                    .map_err(|_| ArchiveError::Invalid("hidden proxy is unreadable"))?;
                proxy.protocol = hidden.protocol();
                proxy.host = hidden.host;
                proxy.port = hidden.port;
                proxy.has_credentials = hidden.credentials.is_some();
                proxy.detail = hidden
                    .core
                    .as_ref()
                    .and_then(|core| core.summary().detail.clone());
                return Ok(ArchivedProxy {
                    proxy,
                    credentials: hidden.credentials,
                    core: hidden.core.map(|core| ArchivedCore::new(core.as_json())),
                    hidden: true,
                });
            }
            if !proxy.protocol.is_native() {
                let stored = secrets
                    .proxy_core(id)?
                    .ok_or(ArchiveError::Invalid("proxy settings are missing"))?;
                let core = std::str::from_utf8(&stored)
                    .ok()
                    .and_then(|json| cm_proxy_link::CoreSpec::from_json(json).ok())
                    .ok_or(ArchiveError::Invalid("proxy settings are invalid"))?;
                return Ok(ArchivedProxy {
                    proxy,
                    credentials: None,
                    core: Some(ArchivedCore::new(core.as_json())),
                    hidden: is_managed,
                });
            }
            let credentials = if proxy.has_credentials {
                Some(
                    secrets
                        .proxy_credentials(id)?
                        .ok_or(ArchiveError::Invalid("proxy credentials are missing"))?,
                )
            } else {
                None
            };
            Ok::<_, ArchiveError>(ArchivedProxy {
                proxy,
                credentials,
                core: None,
                hidden: is_managed,
            })
        })
        .transpose()?;
    let (platform, architecture) = format::platform()?;
    let browser = if matches!(
        (platform, architecture),
        ("macos", "aarch64") | ("windows", "x86_64")
    ) {
        let identity = store.browser_identity(id)?;
        let mut key = zeroize::Zeroizing::new([0_u8; 32]);
        getrandom::fill(key.as_mut()).map_err(std::io::Error::other)?;
        Some(super::browser_metadata::ArchivedBrowser {
            seed: identity.seed,
            algorithm_version: identity.algorithm_version,
            encryption_version: cm_store::BROWSER_ENCRYPTION_VERSION,
            key: cm_platform::BrowserEncryptionKey::from_bytes(*key),
            profile_present: false,
            profile_format_version: super::browser_metadata::PROFILE_FORMAT_VERSION,
            chromium_major: super::browser_metadata::CHROMIUM_MAJOR,
        })
    } else {
        None
    };
    // Older Apps would run a proxy that is not SOCKS5 as SOCKS5: schema 4 makes them refuse it.
    let schema = match (&proxy, &browser) {
        (Some(proxy), _) if proxy.core.is_some() => 4,
        (_, Some(_)) => 3,
        _ => 2,
    };
    Ok(Manifest {
        schema,
        platform: platform.into(),
        architecture: architecture.into(),
        created_at: Timestamp::now(),
        app_version: cm_proto::VERSION.into(),
        instance,
        avatar_image: None,
        claude_email: None,
        desktop_keyring: super::desktop_keyring::collect(secrets, id)?,
        proxy,
        external_folders: Vec::new(),
        port_forwards: store
            .port_forwards()?
            .into_iter()
            .filter(|rule| rule.instance == id)
            .map(Into::into)
            .collect(),
        entries: Vec::new(),
        browser,
        legacy_hardware_missing: false,
    })
}
