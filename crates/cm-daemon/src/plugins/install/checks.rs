//! What a package's signed document must say before anything is downloaded, its signature already
//! checked by the store client: the plugin asked for and no other, newer than what is installed,
//! made for this app and this computer, native only from official publishers, only permissions this
//! app knows and grants such a publisher, no larger than the publisher may send, and not stopped by
//! the blocklist. Anything else is refused.

use std::path::Path;
use std::sync::Arc;

use cm_proto::plugin_api::Scope;
use cm_proto::{ApiError, ErrorCode, PluginKind, PublisherTier};

use super::names::{is_plugin_id, is_sha256, is_slug};
use super::release::Release;
use super::unpack::Limits;
use crate::app_store::PackageDocument;
use crate::plugins::account::{self, AccountText};
use crate::update::version::Version;

pub(crate) const WASM_TARGET: &str = "wasm32-wasip3";
pub(crate) const NATIVE_TARGETS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-pc-windows-msvc"];
const MIB: u64 = 1024 * 1024;

/// The computer a native plugin's program must be built for here, if the store builds any.
pub(crate) fn this_target() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(NATIVE_TARGETS[0])
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some(NATIVE_TARGETS[1])
    } else {
        None
    }
}

/// The store's limits for a publisher's packages.
pub(crate) fn limits(tier: PublisherTier) -> Limits {
    Limits::for_zip(match tier {
        PublisherTier::Regular => 50 * MIB,
        PublisherTier::Partner => 200 * MIB,
        PublisherTier::Official => 512 * MIB,
    })
}

/// What is installed of the plugin, when it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Installed<'a> {
    pub(crate) id: &'a str,
    pub(crate) kind: PluginKind,
    pub(crate) release: Release,
}

/// The app and computer a package must suit.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Here {
    pub(crate) app: Version,
    pub(crate) target: Option<&'static str>,
}

impl Here {
    pub(crate) fn current() -> Self {
        Self {
            app: Version::current(),
            target: this_target(),
        }
    }
}

/// The release `document` is, once it may replace `installed` here. The blocklist is asked
/// separately (`blocked`), since it changes while a package downloads.
pub(crate) fn check(
    document: &PackageDocument,
    slug: &str,
    installed: Option<Installed<'_>>,
    here: Here,
) -> Result<Release, ApiError> {
    let release = Release::new(&document.version, document.build).ok_or_else(|| {
        invalid(
            "version",
            "the version is not MAJOR.MINOR.PATCH and a build",
        )
    })?;
    if !is_plugin_id(&document.plugin) || !is_slug(&document.slug) {
        return Err(invalid("document", "the plugin's id or slug is malformed"));
    }
    if document.slug != slug {
        return Err(invalid("slug", "the package is of another plugin"));
    }
    if let Some(installed) = installed {
        if document.plugin != installed.id {
            return Err(invalid("plugin", "the package names another plugin id"));
        }
        if document.kind != installed.kind {
            return Err(invalid(
                "kind",
                "the plugin changed between app and account level",
            ));
        }
        if release <= installed.release {
            return Err(invalid(
                "not_newer",
                "the package is not newer than the installed one",
            )
            .with_param("version", &document.version)
            .with_param("build", document.build));
        }
    }
    check_targets(document)?;
    check_permissions(document)?;
    if !is_sha256(&document.package.sha256) || document.package.size == 0 {
        return Err(invalid(
            "package",
            "the package's hash or size is malformed",
        ));
    }
    if document.package.size > limits(document.developer.tier).zip {
        return Err(invalid(
            "too_large",
            "the package is larger than its publisher may send",
        ));
    }
    let minimum = Version::parse(&document.min_app)
        .ok_or_else(|| invalid("min_app", "the minimum app version is malformed"))?;
    if here.app < minimum {
        return Err(ApiError::new(
            ErrorCode::PluginNeedsNewerApp,
            "the plugin needs a newer version of the app",
        )
        .with_param("minimum", minimum));
    }
    if document.native {
        if document.developer.tier != PublisherTier::Official {
            return Err(invalid(
                "native_not_allowed",
                "only official publishers run programs",
            ));
        }
        let runs_here = here
            .target
            .is_some_and(|target| document.targets.iter().any(|listed| listed == target));
        if !runs_here {
            return Err(ApiError::new(
                ErrorCode::PluginUnsupported,
                "the plugin has no program for this computer",
            ));
        }
    }
    Ok(release)
}

fn check_targets(document: &PackageDocument) -> Result<(), ApiError> {
    let targets = &document.targets;
    let is_consistent = if document.native {
        !targets.is_empty()
            && targets.len() <= NATIVE_TARGETS.len()
            && targets
                .iter()
                .all(|target| NATIVE_TARGETS.contains(&target.as_str()))
            && targets
                .iter()
                .enumerate()
                .all(|(at, target)| !targets[..at].contains(target))
    } else {
        targets.len() == 1 && targets[0] == WASM_TARGET
    };
    if is_consistent {
        Ok(())
    } else {
        Err(invalid(
            "targets",
            "the package's targets do not match its kind",
        ))
    }
}

/// Every permission must be one this app knows; those kept for later versions only for
/// official native plugins. Hosts must be plain DNS names.
fn check_permissions(document: &PackageDocument) -> Result<(), ApiError> {
    let may_have_reserved = document.native && document.developer.tier == PublisherTier::Official;
    for (at, permission) in document.permissions.iter().enumerate() {
        if document.permissions[..at].contains(permission) {
            return Err(invalid("permissions", "a permission is listed twice"));
        }
        let is_reserved = cm_plugin_channel::RESERVED_PERMISSIONS.contains(&permission.as_str());
        if is_reserved && !may_have_reserved {
            return Err(invalid(
                "scope_not_allowed",
                "only official native plugins may have this permission",
            ));
        }
        if !is_reserved && !is_known_permission(permission) {
            return Err(invalid(
                "unknown_scope",
                "a permission this app does not know",
            ));
        }
    }
    if !document.network.iter().all(|host| is_host(host)) {
        return Err(invalid("network", "a host is not a plain DNS name"));
    }
    Ok(())
}

/// A scope of the daemon's methods, or one of the plugin host's own services.
pub(crate) fn is_known_permission(permission: &str) -> bool {
    cm_plugin_channel::HOST_PERMISSIONS.contains(&permission)
        || serde_json::from_value::<Scope>(serde_json::Value::from(permission)).is_ok()
}

/// A lowercase DNS name of at least two labels whose last is letters (or punycode), as the
/// store's manifest rules allow: no IP address, port, wildcard or trailing dot.
fn is_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let is_label = |label: &&str| {
        let bytes = label.as_bytes();
        (1..=63).contains(&bytes.len())
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
            && bytes.first() != Some(&b'-')
            && bytes.last() != Some(&b'-')
    };
    let top_is_name = labels.last().is_some_and(|top| {
        top.starts_with("xn--") || (top.len() >= 2 && top.bytes().all(|b| b.is_ascii_lowercase()))
    });
    host.len() <= 253 && labels.len() >= 2 && labels.iter().all(is_label) && top_is_name
}

/// `plugin_package_invalid`, with `reason` for the log.
/// The skills, commands and agents the package unpacked in `folder` gives its accounts, each
/// file checked (`crate::plugins::account`): hooks, scripts, programs and Markdown that would
/// run commands, read files or widen permissions refuse the whole package.
pub(crate) fn account_text(folder: &Path) -> Result<Option<Arc<AccountText>>, ApiError> {
    account::load(folder)
        .map(|text| text.map(Arc::new))
        .map_err(|error| {
            invalid(
                "account_files",
                &format!("the package's files for accounts are refused: {error}"),
            )
        })
}

pub(crate) fn invalid(reason: &str, message: &str) -> ApiError {
    ApiError::new(ErrorCode::PluginPackageInvalid, message).with_param("reason", reason)
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "account_files_tests.rs"]
mod account_files_tests;
