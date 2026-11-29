use std::io;
use std::path::PathBuf;

use cm_model::{Instance, InstanceId};
use cm_platform::BrowserEncryptionKey;
use cm_proto::BrowserLeftOut;
use cm_store::BrowserIdentity;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

#[cfg(all(test, windows, target_arch = "x86_64"))]
pub(crate) use super::native_windows::{real_core, real_core_site};

pub(crate) struct ProfileCopy {
    pub instance: Instance,
    pub target: InstanceId,
    pub profile: PathBuf,
    pub identity: BrowserIdentity,
    pub source_key: Option<BrowserEncryptionKey>,
    pub target_key: BrowserEncryptionKey,
}

const LEFT_OUT_KINDS: [&str; 4] = [
    "device_session",
    "passkeys",
    "chrome_sign_in",
    "app_bound_cookie",
];
const MAX_LEFT_OUT_SITES: usize = 64;

/// The core's `left_out` object: device-bound sign-ins it dropped from the copy.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LeftOutReceipt {
    kinds: Vec<String>,
    sites: Vec<String>,
}

impl LeftOutReceipt {
    pub(super) fn validate(receipt: Option<Self>) -> io::Result<BrowserLeftOut> {
        let Some(Self { kinds, sites }) = receipt else {
            return Ok(BrowserLeftOut::default());
        };
        let site = |site: &String| {
            (1..=253).contains(&site.len())
                && site.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".-".contains(&byte)
                })
        };
        let valid = !kinds.is_empty()
            && kinds
                .iter()
                .all(|kind| LEFT_OUT_KINDS.contains(&kind.as_str()))
            && kinds.is_sorted_by(|a, b| a < b)
            && sites.len() <= MAX_LEFT_OUT_SITES
            && sites.iter().all(site)
            && sites.is_sorted_by(|a, b| a < b);
        if !valid {
            return Err(io::Error::other("invalid portable browser receipt"));
        }
        Ok(BrowserLeftOut { kinds, sites })
    }
}

/// The browser core installed with this program is missing or failed its check, so no profile
/// can be converted until Claude Manager is installed again.
#[derive(Debug)]
pub(crate) struct CoreUnavailable;

impl std::fmt::Display for CoreUnavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the browser files of this installation are incomplete")
    }
}

impl std::error::Error for CoreUnavailable {}

/// Why the installed core can't be used, logged here because the reply says only that.
#[cfg_attr(
    not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    )),
    allow(dead_code)
)]
pub(super) fn core_unavailable(error: &io::Error) -> io::Error {
    tracing::warn!(%error, "the browser core failed its check for an account copy");
    io::Error::other(CoreUnavailable)
}

pub(crate) fn is_core_unavailable(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<CoreUnavailable>())
}

/// Converts the copy to the target key. Returns the device-bound sign-ins the core left out.
pub(crate) async fn rekey(
    copy: ProfileCopy,
    token: &CancellationToken,
) -> io::Result<BrowserLeftOut> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    return super::native::rekey(copy, token).await;
    #[cfg(all(windows, target_arch = "x86_64"))]
    return super::native_windows::rekey(copy, token).await;
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    )))]
    {
        let _ = (copy, token);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "portable browser copies require a supported platform",
        ))
    }
}

impl ProfileCopy {
    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    ))]
    pub(super) fn configuration(&self, nonce: &str) -> io::Result<Zeroizing<Vec<u8>>> {
        if !cm_store::is_supported_browser_fingerprint_version(self.identity.algorithm_version)
            || self.target.as_uuid().is_nil()
            || !matches!(
                (self.identity.encryption_version, &self.source_key),
                (0, None) | (1, Some(_))
            )
            || !self.profile.is_absolute()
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
            return Err(io::Error::other("invalid portable browser identity"));
        }
        #[derive(Serialize)]
        struct Encryption<'a> {
            version: u32,
            #[serde(skip_serializing_if = "Option::is_none")]
            key: Option<&'a str>,
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Operation<'a> {
            kind: &'static str,
            target_account: &'a str,
            target_key: &'a str,
            nonce: &'a str,
        }
        #[derive(Serialize)]
        struct Configuration<'a> {
            v: u8,
            op: &'static str,
            account: &'a str,
            name: &'a str,
            color: &'static str,
            algorithm: u32,
            seed: &'a str,
            url: &'static str,
            language: &'a str,
            timezone: &'a str,
            geo_latitude: Option<f64>,
            geo_longitude: Option<f64>,
            geo_accuracy: Option<f64>,
            encryption: Encryption<'a>,
            operation: Operation<'a>,
        }
        let regional = super::regional::from_environment(&self.instance.environment)
            .map_err(io::Error::other)?;
        let seed = encode(self.identity.seed.as_slice());
        let source_key = self.source_key.as_ref().map(|key| encode(key.as_bytes()));
        let target_key = encode(self.target_key.as_bytes());
        let account = self.instance.id.as_uuid().simple().to_string();
        let target_account = self.target.as_uuid().simple().to_string();
        serde_json::to_vec(&Configuration {
            v: 1,
            op: "configure",
            account: &account,
            name: self.instance.name.as_str(),
            color: "#9195a1",
            algorithm: self.identity.algorithm_version,
            seed: &seed,
            url: "about:blank",
            language: &regional.language,
            timezone: &regional.timezone,
            geo_latitude: None,
            geo_longitude: None,
            geo_accuracy: None,
            encryption: Encryption {
                version: self.identity.encryption_version,
                key: source_key.as_ref().map(|key| key.as_str()),
            },
            operation: Operation {
                kind: "rekey_profile",
                target_account: &target_account,
                target_key: &target_key,
                nonce,
            },
        })
        .map(Zeroizing::new)
        .map_err(io::Error::other)
    }
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
pub(super) fn encode(bytes: &[u8]) -> Zeroizing<String> {
    use std::fmt::Write;
    let mut encoded = Zeroizing::new(String::with_capacity(bytes.len() * 2));
    for byte in bytes {
        write!(&mut *encoded, "{byte:02x}").expect("writing to a String cannot fail");
    }
    encoded
}
