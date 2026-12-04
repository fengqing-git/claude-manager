//! Google Chrome in an account's Linux: the latest `google-chrome-stable` from Google's apt
//! repository, trusted through the one signing key pinned here, with the packages our display
//! program needs, plus that program and Chrome's launcher. It shares the machinery of Claude
//! Desktop's installation (`install`, `scope`, `flight`) and has a stamp of its own.
//!
//! Once Linux is set up, each boot installs the packages alone when they are missing; our files
//! come with the first [`install`] for a session. A newer Chrome is looked for once a day after
//! a boot, in the background ([`update_when_due`], `updates`). Nothing here writes the guest
//! browser's wiring (`crate::guest_browser`).

mod script;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use cm_model::DesktopApp;
use sha2::{Digest, Sha256};

use super::flight;
use super::install::{self, Job, Target};
use super::status::Found;
use super::updates::{self, Opening};
use super::{DesktopAssets, DesktopProgress, Hashes, hex};
use crate::error::{InstanceError, Result, excerpt};
use crate::runtime::Inner;

pub(super) const LAUNCHER: &str = include_str!("cm-chrome-session");
/// Chrome, what the display program needs, and fonts: without DejaVu, `sans-serif` is a
/// monospaced font.
const PACKAGES: [&str; 8] = [
    "libglib2.0-bin",
    "gnome-keyring",
    "dbus-user-session",
    "xdg-desktop-portal-gtk",
    "fonts-dejavu-core",
    "fonts-noto-cjk",
    "fonts-noto-color-emoji",
    "google-chrome-stable",
];
/// The sha256 of our files as installed, and when apt last looked for a newer Chrome.
const STATE_PATH: &str = "/var/lib/cm/browser/state";
/// Held shared by every open session of Chrome (`cm-chrome-session`), and exclusively by an
/// update while it installs (`script::update`).
pub(super) const LOCK_PATH: &str = "/var/lib/cm/browser/lock";
const STATUS_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum ChromeError {
    #[error("Google Chrome has no Linux build for {0}")]
    Unsupported(String),
    #[error("the signing key of Google Chrome's package repository is not the pinned one")]
    SigningKey,
    #[error("downloading Google Chrome failed: {0}")]
    Download(String),
    #[error("installing Google Chrome failed: {0}")]
    Failed(String),
}

fn launcher_hash() -> String {
    hex(&Sha256::digest(LAUNCHER.as_bytes()))
}

/// Chrome, the packages and the repository it is updated from are in place, as an installation
/// of ours recorded; our own files aside.
fn is_present(found: &Found) -> bool {
    found.checked.is_some()
        && !PACKAGES
            .iter()
            .copied()
            .chain([script::KEYRING_PATH, script::LIST_PATH])
            .any(|wanted| found.missing.iter().any(|missing| missing == wanted))
}

/// Asked as the user, without apt.
async fn read_status(inner: &Arc<Inner>) -> Result<Found> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        timeout: STATUS_TIMEOUT,
        max_output: 16 * 1024,
        ..RunOpts::default()
    };
    let output = client.run(&script::status(), options).await?;
    if !output.status.is_success() {
        return Err(InstanceError::GuestCommand {
            action: "checking Google Chrome",
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        });
    }
    let found = Found::parse(&output.stdout_text());
    inner
        .has_chrome
        .store(is_present(&found), Ordering::Release);
    Ok(found)
}

/// Asks Linux whether Google Chrome is there, and keeps the answer (`has_chrome`).
pub(crate) async fn check_present(inner: &Arc<Inner>) -> Result<bool> {
    Ok(is_present(&read_status(inner).await?))
}

/// Whether Chrome, what it needs, and our current files are in place.
pub(super) async fn is_installed(inner: &Arc<Inner>, assets: &DesktopAssets) -> Result<bool> {
    let mut hashes = assets.load_blocking().await?.hashes;
    hashes.launcher = launcher_hash();
    Ok(read_status(inner).await?.is_current(&hashes))
}

/// Installs what is missing and our current files. One run at a time per account, as for
/// Claude Desktop (`flight`); an update in the background gives way to it. Never looks for a
/// newer Chrome: the window would wait for its download ([`update_when_due`]).
pub(super) async fn install(
    inner: &Arc<Inner>,
    assets: &DesktopAssets,
    progress: &mut (dyn FnMut(DesktopProgress) + Send),
) -> Result<()> {
    let work = {
        let inner = Arc::clone(inner);
        let assets = assets.clone();
        async move { prepare(&inner, &assets).await }
    };
    flight::run_held(inner, &inner.chrome, work, progress).await
}

async fn prepare(inner: &Arc<Inner>, assets: &DesktopAssets) -> Result<()> {
    let mut payload = assets.load_blocking().await?;
    payload.hashes.launcher = launcher_hash();
    let found = read_status(inner).await?;
    if !found.is_supported() {
        return Err(ChromeError::Unsupported(found.architecture).into());
    }
    if found.is_current(&payload.hashes) {
        return Ok(());
    }
    let needs_apt = !is_present(&found);
    // An update in the background gives way: its scope, or apt, is this run's.
    let _opening = Opening::begin(inner, DesktopApp::Chrome, needs_apt);
    if needs_apt {
        // Shown as installing from now on, also while first-time setup finishes.
        inner.chrome.progress.send_replace(Some(DesktopProgress {
            received: 0,
            total: None,
        }));
        flight::wait_for_provisioning(inner).await?;
    }
    let _apt = match needs_apt {
        true => Some(inner.apt_turn.lock().await),
        false => None,
    };
    run_install(
        inner,
        Target::Chrome,
        Some(&payload.hashes),
        payload.display,
        needs_apt,
    )
    .await?;
    inner.has_chrome.store(true, Ordering::Release);
    tracing::info!(instance = %inner.spec.id, "Google Chrome is installed");
    Ok(())
}

/// Once a day, a newer Chrome, after a boot of a Linux that has one (`updates`).
pub(crate) async fn update_when_due(inner: &Arc<Inner>) -> Result<()> {
    if updates::failed_lately(inner, DesktopApp::Chrome) {
        return Ok(());
    }
    let found = read_status(inner).await?;
    if !is_present(&found) || !found.is_update_due() {
        return Ok(());
    }
    updates::run(inner, DesktopApp::Chrome, &script::update("")).await
}

async fn run_install(
    inner: &Arc<Inner>,
    target: Target,
    files: Option<&Hashes>,
    input: Bytes,
    announce: bool,
) -> Result<()> {
    let script = script::install("", files);
    install::run(inner, target, &script, input, Job::Install { announce }).await?;
    Ok(())
}

/// After a boot, or once first-time setup is done: installs the packages when they are not
/// there. Whoever asks for Chrome meanwhile waits for this and sees its download.
pub(crate) async fn keep_installed(inner: &Arc<Inner>) -> Result<()> {
    let work = {
        let inner = Arc::clone(inner);
        async move {
            if is_present(&read_status(&inner).await?) {
                return Ok(());
            }
            flight::wait_for_provisioning(&inner).await?;
            let _apt = inner.apt_turn.lock().await;
            run_install(&inner, Target::Chrome, None, Bytes::new(), true).await?;
            inner.has_chrome.store(true, Ordering::Release);
            tracing::info!(instance = %inner.spec.id, "Google Chrome is installed");
            Ok(())
        }
    };
    flight::run_held(inner, &inner.chrome, work, &mut |_| {}).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(extra: &str) -> Found {
        Found::parse(&format!("arch arm64\n{extra}now 20\n"))
    }

    #[test]
    fn chrome_counts_as_there_only_with_its_packages_repository_and_stamp() {
        assert!(is_present(&found("stamp checked=10\n")));
        assert!(!is_present(&found("")), "no installation of ours");
        for missing in [
            "google-chrome-stable",
            "fonts-dejavu-core",
            script::KEYRING_PATH,
            script::LIST_PATH,
        ] {
            let found = found(&format!("missing {missing}\nstamp checked=10\n"));
            assert!(!is_present(&found), "{missing}");
        }
        // Our files come with the first session; they are no reason to install again.
        let without_files = found(&format!(
            "missing {}\nstamp checked=10\n",
            super::super::DISPLAY_PATH
        ));
        assert!(is_present(&without_files));
    }

    #[test]
    fn the_packages_are_claude_desktops_without_it_plus_chrome_and_fonts() {
        for package in super::super::PACKAGES {
            assert_eq!(
                PACKAGES.contains(&package),
                package != "claude-desktop",
                "{package}"
            );
        }
        for package in [
            "fonts-dejavu-core",
            "fonts-noto-cjk",
            "fonts-noto-color-emoji",
            "google-chrome-stable",
        ] {
            assert!(PACKAGES.contains(&package), "{package}");
        }
    }
}
