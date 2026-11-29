//! What the running Linux costs this computer, for `instance.usage`. Nothing here boots Linux,
//! keeps it from idling out, or counts as its activity.

use std::path::PathBuf;
use std::time::Duration;

use cm_instance::{InstanceError, LinuxUsage, MachineUsage};

use super::RealAccount;

impl RealAccount {
    /// The VM's host processes and disk counters; `NotRunning` unless Linux is ready.
    pub(crate) async fn machine_usage(&self) -> Result<MachineUsage, InstanceError> {
        self.runtime.machine_usage().await
    }

    /// Linux's own view, asked at most once per `period`.
    pub(crate) async fn linux_usage(
        &self,
        period: Duration,
    ) -> Result<Option<LinuxUsage>, InstanceError> {
        self.runtime.linux_usage(period).await
    }

    /// The account's Linux disk on this computer.
    pub(crate) fn disk_path(&self) -> PathBuf {
        self.runtime.disk_path()
    }
}
