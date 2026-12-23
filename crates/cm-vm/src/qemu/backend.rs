//! The management bridge must implement remote SSH and live, isolated host file access.

use super::{ManagementBridge, QemuAssets, QemuFiles};
use crate::{Hypervisor, HypervisorCaps, LaunchedVm, SeedFormat, VmError, VmSpec};
use async_trait::async_trait;
use std::sync::Arc;

pub struct QemuHypervisor {
    assets: QemuAssets,
    bridge: Arc<dyn ManagementBridge>,
}
impl QemuHypervisor {
    pub fn new(assets: QemuAssets, bridge: Arc<dyn ManagementBridge>) -> Self {
        Self { assets, bridge }
    }
}

#[async_trait]
impl Hypervisor for QemuHypervisor {
    fn guest_bridge_seed(&self) -> Result<Option<crate::seed::GuestBridge>, VmError> {
        self.bridge.seed().map(Some)
    }
    fn caps(&self) -> HypervisorCaps {
        HypervisorCaps {
            runtime_share_updates: true,
            seed_format: SeedFormat::NoCloudFat,
            max_mtu: 1500,
            // `Always` where the bundled QEMU refills given-back memory 2 MiB at a time (Windows
            // QEMU patch 0002, about 0.2 s per GiB instead of 15-19 s); not on Windows 10.
            memory_return: super::memory_return::this_pc(),
            // 128 KiB: patch 0002 refills only whole blocks of that size quickly.
            reporting_order: 5,
        }
    }
    async fn prepare(&self, spec: &VmSpec) -> Result<(), VmError> {
        let assets = self.assets.clone();
        tokio::task::spawn_blocking(move || assets.verify())
            .await
            .map_err(|error| {
                VmError::StartFailed(format!("QEMU asset verification task: {error}"))
            })??;
        self.bridge.prepare(spec).await
    }
    async fn launch(&self, spec: VmSpec) -> Result<LaunchedVm, VmError> {
        self.bridge.prepare(&spec).await?;
        let assets = self.assets.clone();
        let bridge = Arc::clone(&self.bridge);
        let directory = spec.state_dir.clone();
        let seed = spec.seed_disk.clone();
        let instance = uuid::Uuid::parse_str(&spec.id)
            .map_err(|_| VmError::InvalidSpec("invalid Windows guest instance ID".into()))?;
        let identity = spec.seed_identity.unwrap_or(instance);
        let (holds, variables) = tokio::task::spawn_blocking(move || {
            cm_platform::create_private_dir(&directory).map_err(|error| {
                VmError::io("preparing QEMU state")(std::io::Error::other(error))
            })?;
            let mut holds = assets.verify()?;
            let guest_bridge = bridge.seed()?;
            crate::seed::windows_seed::migrate(&seed, instance, identity, &guest_bridge)?;
            // Nobody writes the seed between this check and QEMU's exit.
            holds.push(crate::seed::windows_seed::hold(
                &seed,
                instance,
                &guest_bridge,
            )?);
            let (variables, hold) = assets.prepare_variables(&directory)?;
            holds.push(hold);
            Ok::<_, VmError>((holds, variables))
        })
        .await
        .map_err(|error| VmError::StartFailed(format!("QEMU preparation task: {error}")))??;
        super::irqchip::log_once();
        let files = QemuFiles {
            executable: self.assets.executable.path.clone(),
            firmware_code: self.assets.firmware_code.path.clone(),
            firmware_variables: variables,
        };
        let process = super::process::launch(&spec, &files, holds).await?;
        super::lifecycle::finish_launch(self.bridge.as_ref(), &spec, process).await
    }
}
