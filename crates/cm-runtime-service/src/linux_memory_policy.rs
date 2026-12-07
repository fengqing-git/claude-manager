//! Whether the Windows Linux guest hands the memory it frees back to Windows (virtio-balloon
//! free page reporting), shared by the broker and client.
//!
//! Needs the QEMU that `scripts/windows/build-qemu.sh` builds, which `package.py` bundles in place
//! of the stock program: stock QEMU 11.1 fails every report with an error and returns nothing
//! (docs/instance.md, "Linux 釋放的記憶體"). The device is always there. Where Windows offers
//! partial unmap and `WHvAdviseGpaRange`, the same QEMU refills given-back memory 2 MiB at a
//! time, so Linux reports whenever it frees memory (`cm_vm::MemoryReturn::Always`); without
//! them, as on Windows 10, only while the account is quiet (`cm_vm::MemoryReturn::WhileIdle`).

/// Off again only together with a runtime release that bundles a QEMU without the discard patch.
pub const FREE_PAGE_REPORTING: bool = true;

/// Free page reporting only: nothing ever inflates the balloon.
pub const BALLOON: &str = "virtio-balloon-pci,free-page-reporting=on";

/// The device to add after every other one, so existing VMs keep their PCI slots.
pub fn device() -> Option<&'static str> {
    FREE_PAGE_REPORTING.then_some(BALLOON)
}
