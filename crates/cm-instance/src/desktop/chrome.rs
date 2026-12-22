//! Google Chrome in an account's Linux: the latest `google-chrome-stable` from Google's apt
//! repository, trusted through the one signing key pinned here, with the packages our display
//! program needs, plus that program and Chrome's launcher. It shares the machinery of Claude
//! Desktop's installation (`install`, `scope`, `flight`) and has a stamp of its own.
//!
//! Once Linux is set up, each boot installs the packages alone when they are missing; our files
//! come with the first [`install`] for a session. A newer Chrome is looked for in the background
//! once a day, after a boot and for as long as Linux runs ([`update_when_due`],
//! [`keep_updated`], `updates`), and installed also while Chrome is open: the open one goes on
//! as it is and offers to relaunch in its own menu, as on any Linux computer. Nothing here
//! writes the guest browser's wiring (`crate::guest_browser`).

mod script;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use cm_model::DesktopApp;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::flight;
use super::install::{self, Job, Target};
use super::status::Found;
use super::updates::{self, Opening};
use super::{DesktopAssets, DesktopProgress, Hashes, hex};
use crate::error::{InstanceError, Result, chain, excerpt};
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
/// Held shared by a session of Chrome while it starts (`cm-chrome-session`), and exclusively by
/// an update while it installs (`script::update`).
pub(super) const LOCK_PATH: &str = "/var/lib/cm/browser/lock";
const STATUS_TIMEOUT: Duration = Duration::from_secs(30);
/// How long whoever installs waits for an update that is replacing Chrome's files. Unpacking
/// takes less than a minute; one that takes this long hangs.
const UPDATE_WAIT: Duration = Duration::from_secs(5 * 60);
/// How often it is asked whether a day went by. Often, as nothing counts time while this
/// computer sleeps.
const LOOK_INTERVAL: Duration = Duration::from_secs(60 * 60);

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
    let is_updating = updates::is_running(inner, DesktopApp::Chrome);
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
    // dpkg does not call Chrome installed while an update replaces its files.
    if is_present(&found) || !is_updating {
        inner
            .has_chrome
            .store(is_present(&found), Ordering::Release);
    }
    Ok(found)
}

/// The status once no update is at Chrome's files. Stopped there, dpkg would leave a Chrome
/// that does not start until a network mends it, so whoever installs waits for it, as a start
/// does (`cm-chrome-session`).
async fn settled_status(inner: &Arc<Inner>) -> Result<Found> {
    let is_updating = updates::is_running(inner, DesktopApp::Chrome);
    let found = read_status(inner).await?;
    if is_present(&found) || !is_updating {
        return Ok(found);
    }
    show_installing(inner);
    updates::wait_until_over(inner, DesktopApp::Chrome, UPDATE_WAIT).await;
    read_status(inner).await
}

fn show_installing(inner: &Inner) {
    inner.chrome.progress.send_replace(Some(DesktopProgress {
        received: 0,
        total: None,
    }));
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
/// Claude Desktop (`flight`); an update in the background gives way to it, unless it is
/// replacing Chrome's files ([`settled_status`]). Never looks for a newer Chrome: the window
/// would wait for its download ([`update_when_due`]).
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
    let found = settled_status(inner).await?;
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
        show_installing(inner);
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

/// Goes on looking once a day for as long as Linux runs (`tasks`), however long Chrome's
/// windows stay open; the first look is the boot's (`guest_browser`). A Linux without Chrome is
/// not asked.
pub(super) fn keep_updated(inner: &Arc<Inner>, tasks: &CancellationToken) {
    if !inner.updates.lock().starts_looking(tasks) {
        return;
    }
    let inner = Arc::clone(inner);
    let tasks = tasks.clone();
    tokio::spawn(async move {
        let looking = async {
            loop {
                tokio::time::sleep(LOOK_INTERVAL).await;
                if !inner.has_chrome.load(Ordering::Acquire) {
                    continue;
                }
                if let Err(error) = update_when_due(&inner).await {
                    tracing::debug!(instance = %inner.spec.id, error = %chain(&error), "cannot look for a newer Google Chrome");
                }
            }
        };
        tasks.run_until_cancelled(looking).await;
    });
}

/// A newer Chrome when a day went by since the last look, in a Linux that has one (`updates`).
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
            if is_present(&settled_status(&inner).await?) {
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
