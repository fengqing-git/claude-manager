//! The hardware identity one Linux VM presents.
//!
//! Every account gets a profile generated from the catalog of real machines for the host's
//! architecture: real vendor strings, real model names, serial numbers in the vendor's own
//! format. The profile is fixed when the account is created and can be edited afterwards, but
//! never silently regenerated: a fingerprint that changes between boots is worse than a plain
//! one.

mod allocation;
mod catalog;
mod chassis;
mod generate;
mod identity;
mod presentation;
mod profile;
mod stream;

pub use catalog::{PresetSummary, preset_summaries};
pub use identity::{
    AcpiIdentity, BiosIdentity, BoardIdentity, ChassisIdentity, CpuIdentity, CpuVendor,
    DiskIdentity, DisplayIdentity, GpuIdentity, HardwareArch, MemoryModule, NicIdentity,
    SystemIdentity, TpmIdentity, UsbDevice,
};
pub use presentation::{
    ArmCpuModel, DiskModel, GpuModel, HardwarePresentation, NicModel, UsbControllerModel,
};
pub use profile::{HardwareEdit, HardwareError, HardwareProfile, HostIdentity, legacy_mac};
#[cfg(test)]
mod tests;
