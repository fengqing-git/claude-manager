//! Logs this app's own reading of whether Linux would start without the PIC (`-machine
//! q35,pic=off`), which makes QEMU run the APIC in the hypervisor. The runtime service decides
//! and builds the real launch arguments; this runs the same pure rule
//! (`linux_cpu_policy::pic_off`) on this machine so the app log can say what the rule gives,
//! which may differ if the app and the service are different versions. A successful read is
//! logged once; a failed one is logged again only when its error text changes, as in the service.

use cm_runtime_service::linux_cpu_policy;
use std::sync::Mutex;

struct State {
    done: bool,
    last_error: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    done: false,
    last_error: None,
});

pub(super) fn log_once() {
    let mut state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if state.done {
        return;
    }
    let features = cm_platform::whpx_irqchip_features();
    let readable = features.is_ok();
    let (off, reason) = linux_cpu_policy::pic_off(features);
    if readable {
        state.done = true;
    } else if state.last_error.as_deref() == Some(reason.as_str()) {
        return;
    } else {
        state.last_error = Some(reason.clone());
    }
    if off {
        tracing::info!(%reason, "by this machine's rule the runtime service would start Linux with -machine q35,pic=off (APIC in the hypervisor); the service decides");
    } else {
        tracing::info!(%reason, "by this machine's rule the runtime service would start Linux with -machine q35; the service decides");
    }
}
