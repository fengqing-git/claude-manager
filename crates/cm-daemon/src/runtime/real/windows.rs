use std::sync::Arc;

use super::windows_assets::{self, context};
use cm_instance::{DesktopAssets, OfflinePackages};
use cm_runtime_service::manifest::{Role, safe_path};
use cm_runtime_service::windows::InstalledRelease;
use cm_vm::qemu::{PinnedFile, QemuAssets, QemuHypervisor, SerialBridge};

/// What the signed release provides for Linux.
pub(super) struct Signed {
    pub(super) hypervisor: Arc<QemuHypervisor>,
    /// The Debian packages setup installs, when the release ships them.
    pub(super) packages: Option<OfflinePackages>,
    /// Claude Desktop's display program, when the release ships it.
    pub(super) desktop: Option<DesktopAssets>,
}

pub(super) fn hypervisor() -> std::io::Result<Signed> {
    let release = InstalledRelease::control_current()
        .map_err(|error| context("verify installed control release", error))?;
    cm_runtime_service::windows::verify(&release)
        .map_err(|error| context("verify installed runtime service", error))?;
    let pinned = |path: &std::path::Path, role: Role| -> std::io::Result<PinnedFile> {
        if !safe_path(path) {
            return Err(invalid());
        }
        let member = release
            .manifest
            .files
            .iter()
            .find(|member| member.path == path && member.role == role)
            .ok_or_else(invalid)?;
        let mut sha256 = [0_u8; 32];
        for (index, byte) in sha256.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&member.sha256[index * 2..index * 2 + 2], 16)
                .map_err(|_| invalid())?;
        }
        Ok(PinnedFile {
            path: release.root.join(path),
            sha256,
        })
    };
    let metadata = pinned(std::path::Path::new("linux/assets.json"), Role::Data)
        .map_err(|error| context("locate signed linux/assets.json", error))?;
    let mut file = metadata
        .verify()
        .map_err(|error| context("verify linux/assets.json", std::io::Error::other(error)))?;
    let assets = windows_assets::read(&mut file)?;
    let declared = release
        .manifest
        .linux
        .as_ref()
        .ok_or_else(|| context("locate Linux configuration in signed inventory", invalid()))?;
    assets.validate(&declared.qemu, &declared.firmware_code)?;
    let qemu = QemuAssets {
        executable: pinned(&assets.qemu, Role::LinuxQemu)
            .map_err(|error| context("locate signed QEMU executable", error))?,
        firmware_code: pinned(&assets.firmware_code, Role::LinuxFirmware)
            .map_err(|error| context("locate signed QEMU firmware", error))?,
        variables_template: pinned(&assets.variables_template, Role::Data)
            .map_err(|error| context("locate signed QEMU variable template", error))?,
    };
    let bridge = SerialBridge::new(
        pinned(&assets.helper, Role::Data)
            .map_err(|error| context("locate signed guest bridge", error))?,
        assets
            .packages
            .iter()
            .map(|path| pinned(path, Role::Data))
            .collect::<std::io::Result<_>>()
            .map_err(|error| context("locate signed guest packages", error))?,
    )
    .with_previous_helpers(assets.previous_helpers().unwrap_or_default());
    let packages = setup_packages(&assets.setup_packages, |path| pinned(path, Role::Data));
    let desktop = desktop_display(assets.desktop_display.as_deref(), |path| {
        pinned(path, Role::Data)
    });
    Ok(Signed {
        hypervisor: Arc::new(QemuHypervisor::new(qemu, Arc::new(bridge))),
        packages,
        desktop,
    })
}

/// Only a file the signed inventory lists, with the hash it signed; anything wrong just means
/// no Claude Desktop.
fn desktop_display(
    path: Option<&std::path::Path>,
    pinned: impl Fn(&std::path::Path) -> std::io::Result<PinnedFile>,
) -> Option<DesktopAssets> {
    let Some(path) = path else {
        tracing::info!("this Windows release ships no display program for Claude Desktop");
        return None;
    };
    match pinned(path) {
        Ok(file) => Some(DesktopAssets::pinned(file.path, file.sha256)),
        Err(error) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "the release's display program for Claude Desktop is unusable");
            None
        }
    }
}

/// Only files the signed inventory lists, with the hashes it signed; cm-instance also checks
/// them against the pins compiled into it. Anything wrong just means downloading from Debian.
fn setup_packages(
    paths: &[std::path::PathBuf],
    pinned: impl Fn(&std::path::Path) -> std::io::Result<PinnedFile>,
) -> Option<OfflinePackages> {
    if paths.is_empty() {
        tracing::info!("this Windows release ships no Debian packages for setup");
        return None;
    }
    let files = paths
        .iter()
        .map(|path| pinned(path).map(|file| (file.path, file.sha256)))
        .collect::<std::io::Result<Vec<_>>>();
    let checked = files
        .map_err(|error| crate::errors::Chain(&error).to_string())
        .and_then(|files| {
            OfflinePackages::from_files(&files)
                .map_err(|error| crate::errors::Chain(&error).to_string())
        });
    match checked {
        Ok(packages) => Some(packages),
        Err(error) => {
            tracing::warn!(%error, "the release's Debian packages are unusable; setup will download them");
            None
        }
    }
}

fn invalid() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "invalid signed Linux runtime configuration",
    )
}
