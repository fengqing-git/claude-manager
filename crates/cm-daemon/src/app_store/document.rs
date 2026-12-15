//! The store's signed documents as the app reads them once their signature verified
//! (`docs/app-store.md`): a package (`storePackage`), the blocklist (`storeBlocklist`) and a
//! license (`storeLicense`). Unknown fields are ignored; a missing field or a wrong type refuses
//! the whole document, and so does a package whose names, hashes or sizes are out of bounds.

use std::collections::BTreeSet;

use cm_proto::{PluginBlock, PluginBlockAction, PluginKind, PluginSupport, PublisherTier};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::sentences;
use super::text::{is_host, is_package_path, is_sha256, is_slug, is_uuid, one_line};
use crate::auth::signed::Versioned;
use crate::update::version::{Version, is_below};

const MIB: u64 = 1024 * 1024;
/// The most entries a package's zip may have.
const MAX_FILES: usize = 5000;
/// The longest reason the blocklist gives, in characters.
const MAX_REASON_CHARS: usize = 500;
/// What plugins that are not native run as.
pub(crate) const WASM_TARGET: &str = "wasm32-wasip3";
/// The store's name for this kind of computer, for native plugins.
pub(crate) const THIS_TARGET: Option<&str> =
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    };

/// A version of a plugin as the store signed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackageDocument {
    pub(crate) v: u32,
    pub(crate) typ: String,
    /// The plugin's id in the store; a slug always names the same id.
    pub(crate) plugin: String,
    pub(crate) slug: String,
    pub(crate) version: String,
    /// Which build of `version`, from 1.
    pub(crate) build: u32,
    pub(crate) kind: PluginKind,
    pub(crate) native: bool,
    /// `wasm32-wasip3`, or the computers a native plugin has a program for.
    pub(crate) targets: Vec<String>,
    pub(crate) developer: Developer,
    /// The scopes its manifest lists, in its order, without the implied ones (`network` with
    /// hosts, `ui` with pages, `storage` always).
    pub(crate) permissions: Vec<String>,
    /// The hosts it may connect to, in its manifest's order.
    pub(crate) network: Vec<String>,
    /// The whole zip.
    pub(crate) package: PackageFile,
    /// Every file in the zip, by the byte order of their paths.
    pub(crate) files: Vec<PackageEntry>,
    /// `None` for packages published without review, which only development keys sign.
    #[serde(deserialize_with = "present")]
    pub(crate) review: Option<Review>,
    pub(crate) min_app: String,
    pub(crate) issued_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Developer {
    pub(crate) id: String,
    pub(crate) tier: PublisherTier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PackageFile {
    pub(crate) sha256: String,
    pub(crate) size: u64,
}

/// A file in the zip, unpacked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PackageEntry {
    pub(crate) path: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Review {
    pub(crate) id: String,
    pub(crate) verdict: String,
    #[serde(deserialize_with = "present")]
    pub(crate) risk: Option<i64>,
}

/// A field that may be `null` but must be there.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

impl PackageDocument {
    /// What the rest of the app relies on beyond the types: ids, names, hashes and sizes in
    /// bounds. Answers what is wrong.
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        let max = self.max_size();
        let checks = [
            (is_uuid(&self.plugin) && is_uuid(&self.developer.id), "id"),
            (is_slug(&self.slug), "slug"),
            (
                Version::parse(&self.version).is_some() && Version::parse(&self.min_app).is_some(),
                "version",
            ),
            ((1..=i32::MAX.unsigned_abs()).contains(&self.build), "build"),
            (
                is_sha256(&self.package.sha256) && (1..=max).contains(&self.package.size),
                "package",
            ),
            (
                !self.targets.is_empty()
                    && self.targets.len() <= 8
                    && self.targets.iter().all(|target| is_name(target, 64)),
                "targets",
            ),
            (
                self.permissions.len() <= 64
                    && self.permissions.iter().all(|scope| is_name(scope, 64)),
                "permissions",
            ),
            (
                self.network.len() <= 64 && self.network.iter().all(|host| is_host(host)),
                "network",
            ),
            (self.files_are_sound(max), "files"),
        ];
        match checks.into_iter().find(|(sound, _)| !sound) {
            Some((_, reason)) => Err(reason),
            None => Ok(()),
        }
    }

    /// Plain paths, each once even ignoring case, none also another's folder, and no more in
    /// all than a zip of its tier may unpack to.
    fn files_are_sound(&self, max: u64) -> bool {
        let total = self
            .files
            .iter()
            .try_fold(0_u64, |total, file| total.checked_add(file.size));
        let named = !self.files.is_empty()
            && self.files.len() <= MAX_FILES
            && total.is_some_and(|total| total <= max.saturating_mul(4))
            && self
                .files
                .iter()
                .all(|file| is_package_path(&file.path) && is_sha256(&file.sha256));
        if !named {
            return false;
        }
        let paths: BTreeSet<String> = self
            .files
            .iter()
            .map(|file| file.path.to_lowercase())
            .collect();
        paths.len() == self.files.len()
            && paths.iter().all(|path| {
                let folder = format!("{path}/");
                paths
                    .range(folder.clone()..)
                    .next()
                    .is_none_or(|next| !next.starts_with(&folder))
            })
    }

    /// The largest zip its publisher's tier may publish.
    pub(crate) fn max_size(&self) -> u64 {
        match self.developer.tier {
            PublisherTier::Regular => 50 * MIB,
            PublisherTier::Partner => 200 * MIB,
            PublisherTier::Official => 512 * MIB,
        }
    }

    /// Whether it runs here: on `app`, with a program for this computer, asking only for
    /// scopes this version knows.
    pub(crate) fn support(&self, app: Version) -> PluginSupport {
        if self
            .permissions
            .iter()
            .any(|scope| !sentences::is_known(scope))
        {
            return PluginSupport::NeedsNewerApp;
        }
        support(app, &self.min_app, self.native, &self.targets)
    }

    /// A native program runs only when Claude Manager itself published it.
    pub(crate) fn native_allowed(&self) -> bool {
        !self.native || self.developer.tier == PublisherTier::Official
    }
}

/// Whether a plugin of `min_app` and `targets` runs on `app` on this computer.
pub(crate) fn support(
    app: Version,
    min_app: &str,
    native: bool,
    targets: &[String],
) -> PluginSupport {
    let runs_here = |target: &str| targets.iter().any(|listed| listed == target);
    if Version::parse(min_app).is_none() || is_below(app, min_app) {
        PluginSupport::NeedsNewerApp
    } else if (native && THIS_TARGET.is_some_and(runs_here)) || (!native && runs_here(WASM_TARGET))
    {
        PluginSupport::Supported
    } else {
        PluginSupport::Unsupported
    }
}

fn is_name(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// The plugins and versions the store stops, whole: a newer list replaces an older one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BlocklistDocument {
    pub(crate) v: u32,
    pub(crate) typ: String,
    /// Larger for every change, never smaller; the same serial is always the same list.
    pub(crate) serial: u64,
    /// When the list last changed.
    pub(crate) issued_at: Timestamp,
    pub(crate) items: Vec<BlocklistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BlocklistItem {
    /// The plugin's id in the store, which entries are matched by.
    pub(crate) plugin: String,
    pub(crate) slug: String,
    pub(crate) versions: BlockedVersions,
    /// `disable` or `uninstall`.
    pub(crate) action: String,
    /// For the person.
    pub(crate) reason: String,
}

/// `"*"` for every version, or a list of versions with each of their builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum BlockedVersions {
    Every(String),
    Listed(Vec<String>),
}

impl BlocklistDocument {
    /// What the list says of `version` of `plugin`: with several entries for it, uninstalling
    /// wins.
    pub(crate) fn blocked(&self, plugin: &str, version: &str) -> Option<PluginBlock> {
        Self::worst(
            self.items
                .iter()
                .filter(|item| item.plugin == plugin && item.covers(version)),
        )
    }

    /// As [`Self::blocked`], by the slug the list names with the id.
    pub(crate) fn blocked_slug(&self, slug: &str, version: &str) -> Option<PluginBlock> {
        Self::worst(
            self.items
                .iter()
                .filter(|item| item.slug == slug && item.covers(version)),
        )
    }

    /// Removing wins over stopping.
    fn worst<'a>(mut entries: impl Iterator<Item = &'a BlocklistItem>) -> Option<PluginBlock> {
        let first = entries.next()?;
        let worst = std::iter::once(first)
            .chain(entries)
            .find(|item| item.action() == PluginBlockAction::Uninstall)
            .unwrap_or(first);
        Some(PluginBlock {
            action: worst.action(),
            reason: one_line(&worst.reason, MAX_REASON_CHARS),
        })
    }
}

impl BlocklistItem {
    /// Anything but a list of versions stops every version: a list never fails to stop what it
    /// names because this build reads it differently.
    fn covers(&self, version: &str) -> bool {
        match &self.versions {
            BlockedVersions::Every(_) => true,
            BlockedVersions::Listed(versions) => versions.iter().any(|listed| listed == version),
        }
    }

    /// An action this build does not know stops the plugin and keeps its data.
    fn action(&self) -> PluginBlockAction {
        if self.action == "uninstall" {
            PluginBlockAction::Uninstall
        } else {
            PluginBlockAction::Disable
        }
    }
}

/// The person's license for a plugin. Only checked and noted: nothing stops a plugin over it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code, reason = "installing and updating calls it")]
pub(crate) struct License {
    pub(crate) v: u32,
    pub(crate) typ: String,
    pub(crate) user: String,
    pub(crate) plugin: String,
    pub(crate) features: Vec<String>,
    pub(crate) exp: Timestamp,
    pub(crate) issued_at: Timestamp,
}

macro_rules! versioned {
    ($($document:ty => $typ:literal),+ $(,)?) => {$(
        impl Versioned for $document {
            const TYP: &'static str = $typ;

            fn version(&self) -> u32 {
                self.v
            }

            fn typ(&self) -> &str {
                &self.typ
            }
        }
    )+};
}

versioned! {
    PackageDocument => "storePackage",
    BlocklistDocument => "storeBlocklist",
    License => "storeLicense",
}

#[cfg(test)]
#[path = "document_tests.rs"]
pub(super) mod tests;
