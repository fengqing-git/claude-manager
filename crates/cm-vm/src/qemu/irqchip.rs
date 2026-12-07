//! Logs once per process whether the runtime service starts Linux with `kernel-irqchip=on`.
//! The service builds the launch arguments and logs its own decision; this runs the same pure
//! rule (`linux_cpu_policy::kernel_irqchip`) so the app log says it too.

use cm_runtime_service::linux_cpu_policy;
use std::sync::Once;

pub(super) fn log_once() {
    static LOGGED: Once = Once::new();
    LOGGED.call_once(|| {
        let (on, reason) = linux_cpu_policy::kernel_irqchip(cm_platform::whpx_irqchip_features());
        if on {
            tracing::info!(%reason, "Linux guests start with kernel-irqchip=on (APIC in the hypervisor)");
        } else {
            tracing::info!(%reason, "Linux guests start without kernel-irqchip=on");
        }
    });
}
