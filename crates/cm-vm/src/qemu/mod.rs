//! Linux VMs on QEMU, with one architecture on both platforms: WHPX through the signed runtime
//! service on Windows, HVF through a per-VM helper on macOS. Lifecycle, QMP and the serial
//! management bridge are shared; only how QEMU starts and how folders are shared differ.

mod assets;
#[cfg(any(windows, target_os = "macos", test))]
mod blockstats;
#[cfg(any(windows, test))]
mod boot_diagnostics;
mod bridge;
#[cfg(windows)]
mod broker;
pub use bridge::{GuestServices, ManagementBridge, SerialBridge};
#[cfg(windows)]
mod backend;
mod config;
mod devices;
#[cfg(any(windows, test))]
mod diagnostics;
#[cfg(any(windows, test))]
mod disk_location;
#[cfg(windows)]
mod irqchip;
#[cfg(any(windows, target_os = "macos", test))]
mod lifecycle;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, test))]
mod memory_return;
#[cfg(windows)]
mod process;
mod qmp;
#[cfg(any(windows, test))]
mod runtime_connect;
pub(crate) mod smbios;
#[cfg(any(windows, test))]
mod startup_rejection;
#[cfg(windows)]
pub(crate) mod windows;

pub use assets::{PinnedFile, QemuAssets};
#[cfg(windows)]
pub use backend::QemuHypervisor;
pub use config::{Endpoints, QemuFiles, arguments};
#[cfg(target_os = "macos")]
pub use macos::{MacAssets, QemuHypervisor};
pub use qmp::Qmp;
pub use smbios::values as smbios_values;
