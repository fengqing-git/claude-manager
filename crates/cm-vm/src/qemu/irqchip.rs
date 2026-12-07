//! Logs once per process whether the runtime service starts Linux with `kernel-irqchip=on`.
//! The service builds the launch arguments and logs its own decision; this runs the same pure
//! rule (`linux_cpu_policy::kernel_irqchip`) so the app log says it too. A failed read is
//! logged but not remembered, as in the service. It cannot see the service's later fallback.

use cm_runtime_service::linux_cpu_policy;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn log_once() {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if LOGGED.load(Ordering::Relaxed) {
        return;
    }
    let features = cm_platform::whpx_irqchip_features();
    let readable = features.is_ok();
    let (on, reason) = linux_cpu_policy::kernel_irqchip(features);
    if on {
        tracing::info!(%reason, "Linux guests start with kernel-irqchip=on (APIC in the hypervisor)");
    } else {
        tracing::info!(%reason, "Linux guests start without kernel-irqchip=on");
    }
    LOGGED.store(readable, Ordering::Relaxed);
}
