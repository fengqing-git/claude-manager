//! macOS: QEMU on Hypervisor.framework. One `cm-vmhelper` per VM starts QEMU in a sandbox and
//! serves its shared folders; SSH uses the same serial bridge as Windows.

mod channel;
mod config;
mod folder_looks;
mod machine;
mod migration;
mod process;
mod processes;
mod share_config;
mod socket;

#[cfg(test)]
mod assets_tests;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use sha2::{Digest, Sha256};

use self::config::VmFiles;
use self::folder_looks::FolderLooks;
use self::machine::Timeouts;
use crate::error::VmError;
use crate::hypervisor::{Hypervisor, LaunchedVm};
use crate::seed::GuestBridge;
use crate::spec::{HypervisorCaps, SeedFormat, VmSpec};

/// Activity Monitor and `ps` name each account's Linux by this program (at most 16 characters,
/// the kernel's limit for a process name).
const QEMU_NAME: &str = "cm-sandbox";
/// Releases before 0.1.39 shipped QEMU under its own name. A daemon put into such a bundle, or a
/// development folder `vm-assets.sh` has not refreshed yet, still finds it there.
const LEGACY_QEMU_NAME: &str = "qemu-system-aarch64";
const FIRMWARE_NAME: &str = "edk2-aarch64-code.fd";
const VARIABLES_NAME: &str = "edk2-arm-vars.fd";
const BRIDGE_NAME: &str = "cm-guest-bridge";
const BRIDGE_LIMIT: u64 = 16 << 20;

/// The programs and firmware one VM needs, all shipped with the app.
#[derive(Debug, Clone)]
pub struct MacAssets {
    pub helper: PathBuf,
    pub qemu: PathBuf,
    pub firmware: PathBuf,
    pub variables_template: PathBuf,
    pub guest_bridge: PathBuf,
}

impl MacAssets {
    /// Finds everything relative to the helper: in an app bundle the data is in `Resources`, in
    /// a development build it is next to the programs.
    pub fn around_helper(helper: &Path) -> Result<Self, VmError> {
        let programs = helper.parent().unwrap_or(Path::new("/"));
        let data = [programs.join("../Resources"), programs.to_owned()]
            .into_iter()
            .find(|root| root.join("qemu").join(FIRMWARE_NAME).is_file())
            .ok_or_else(|| VmError::HelperNotFound {
                searched: vec![programs.join("../Resources/qemu").join(FIRMWARE_NAME)],
            })?;
        let qemu = [QEMU_NAME, LEGACY_QEMU_NAME]
            .map(|name| programs.join(name))
            .into_iter()
            .find(|path| path.is_file())
            .unwrap_or_else(|| programs.join(QEMU_NAME));
        let assets = Self {
            helper: helper.to_owned(),
            qemu,
            firmware: data.join("qemu").join(FIRMWARE_NAME),
            variables_template: data.join("qemu").join(VARIABLES_NAME),
            guest_bridge: data.join("linux-bridge").join(BRIDGE_NAME),
        };
        let missing: Vec<PathBuf> = [
            &assets.qemu,
            &assets.variables_template,
            &assets.guest_bridge,
        ]
        .into_iter()
        .filter(|path| !path.is_file())
        .cloned()
        .collect();
        if missing.is_empty() {
            Ok(assets)
        } else {
            Err(VmError::HelperNotFound { searched: missing })
        }
    }

    fn bridge(&self) -> Result<GuestBridge, VmError> {
        let metadata = std::fs::metadata(&self.guest_bridge)
            .map_err(VmError::io("inspecting the Linux bridge"))?;
        if metadata.len() > BRIDGE_LIMIT {
            return Err(VmError::InvalidSpec("the Linux bridge is too large".into()));
        }
        let helper =
            std::fs::read(&self.guest_bridge).map_err(VmError::io("reading the Linux bridge"))?;
        let helper_sha256 = Sha256::digest(&helper).into();
        Ok(GuestBridge {
            helper,
            helper_sha256,
            packages: Vec::new(),
            previous_helpers: Vec::new(),
        })
    }
}

pub struct QemuHypervisor {
    assets: MacAssets,
}

impl QemuHypervisor {
    pub fn new(assets: MacAssets) -> Self {
        Self { assets }
    }

    pub fn with_helper(helper: &Path) -> Result<Self, VmError> {
        MacAssets::around_helper(helper).map(Self::new)
    }
}

#[async_trait]
impl Hypervisor for QemuHypervisor {
    fn caps(&self) -> HypervisorCaps {
        HypervisorCaps {
            runtime_share_updates: true,
            seed_format: SeedFormat::NoCloudFat,
            max_mtu: 1500,
            memory_return: crate::MemoryReturn::Always,
            // 16 KiB, one page of the Mac: macOS takes back nothing smaller.
            reporting_order: 2,
        }
    }

    fn guest_bridge_seed(&self) -> Result<Option<GuestBridge>, VmError> {
        self.assets.bridge().map(Some)
    }

    async fn prepare(&self, spec: &VmSpec) -> Result<(), VmError> {
        let files = VmFiles::new(&spec.state_dir);
        config::configure_request(spec, &files, &self.assets, &FolderLooks::default()).await?;
        process::check_version(&self.assets.helper).await
    }

    async fn launch(&self, spec: VmSpec) -> Result<LaunchedVm, VmError> {
        let files = VmFiles::new(&spec.state_dir);
        let looks = FolderLooks::default();
        let request = config::configure_request(&spec, &files, &self.assets, &looks).await?;
        let assets = self.assets.clone();
        let ready_files = files.clone();
        let ready_spec = spec.clone();
        tokio::task::spawn_blocking(move || {
            ready_files.prepare()?;
            migration::prepare(&ready_spec, &assets.bridge()?)?;
            ready_files.prepare_variables(&assets.variables_template)
        })
        .await
        .map_err(|error| VmError::StartFailed(format!("preparing the VM files: {error}")))??;
        let (stream, child) = process::spawn(&self.assets.helper, &files.helper_log)?;
        let helper = self.assets.helper.clone();
        machine::establish(
            stream,
            Some((child, helper)),
            request,
            &spec,
            looks,
            Timeouts::default(),
        )
        .await
    }

    async fn boot_succeeded(&self, spec: &VmSpec) -> Result<(), VmError> {
        let state_dir = spec.clone();
        tokio::task::spawn_blocking(move || migration::finish(&state_dir))
            .await
            .map_err(|error| VmError::StartFailed(format!("finishing the migration: {error}")))?
    }
}
