//! Logs whether the runtime service starts Linux without the PIC (`-machine q35,pic=off`), which
//! makes QEMU run the APIC in the hypervisor. The service builds the launch arguments and logs
//! its own decision; this runs the same pure rule (`linux_cpu_policy::pic_off`) so the app log
//! says it too. A failed read is logged but not remembered, as in the service.

use cm_runtime_service::linux_cpu_policy;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn log_once() {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if LOGGED.load(Ordering::Relaxed) {
        return;
    }
    let features = cm_platform::whpx_irqchip_features();
    let readable = features.is_ok();
    let (off, reason) = linux_cpu_policy::pic_off(features);
    if off {
        tracing::info!(%reason, "Linux guests start with -machine q35,pic=off (APIC in the hypervisor)");
    } else {
        tracing::info!(%reason, "Linux guests start with -machine q35");
    }
    LOGGED.store(readable, Ordering::Relaxed);
}
