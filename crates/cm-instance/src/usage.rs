//! What the running VM costs this computer, for the account's usage meters: its host processes
//! and its root disk's counters. Read only when the daemon asks; never boots Linux and never
//! counts as activity.

use cm_platform::ProcessIdentity;
use cm_vm::DiskCounters;

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// One reading of the running VM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineUsage {
    /// Which boot this is; counters of different boots cannot be compared.
    pub generation: u64,
    /// The host processes that run the VM; read each with `cm_platform::process_usage`.
    pub processes: Vec<ProcessIdentity>,
    /// What Linux read from and wrote to its root disk since it booted; `None` when the
    /// hypervisor could not say.
    pub disk: Option<DiskCounters>,
    /// The processors and memory (MiB) this boot was given.
    pub cpus: u32,
    pub memory_mib: u64,
}

/// Fails with `NotRunning` unless Linux is ready.
pub(crate) async fn machine(inner: &Inner) -> Result<MachineUsage> {
    let machine = inner.ready_machine()?;
    let control = machine.control().ok_or(InstanceError::NotRunning)?;
    let usage = control.usage().await?;
    Ok(MachineUsage {
        generation: machine.generation,
        processes: usage.processes,
        disk: usage.disk,
        cpus: machine.cpus,
        memory_mib: machine.memory_mib,
    })
}
