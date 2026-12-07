//! Where the hypervisor faults returned memory back in slowly (`MemoryReturn::WhileIdle`: WHPX
//! without the bundled QEMU's quick refill, as on Windows 10),
//! Linux reports free pages, and so hands memory back to the host, only while the account is
//! quiet: no holds, and no session opened or printed anything for a while. Each boot starts
//! with reporting off: the driver is blacklisted, so it does not load by itself. `memory_trim`
//! turns it on after the quiet wait; a session turns it off before it opens, and output or any
//! other activity as soon as `memory_trim` sees it. A daemon that goes away takes
//! the VM with it, so reporting cannot stay on behind its back. With `MemoryReturn::Always`
//! nothing here runs and the driver loads at boot.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use cm_vm::MemoryReturn;

use crate::error::excerpt;
use crate::idle::is_unheld;
use crate::machine::Machine;
use crate::runtime::Inner;

/// A guest that does not answer must not hold up a session for long; reporting that stays on
/// only costs speed.
const SWITCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Blacklists the driver for the next boots, then unloads it (unbinding it as well, should a
/// kernel have it built in). Fails while a balloon device is still bound.
pub(crate) const OFF_SCRIPT: &str = r#"# cm-memory: reporting off
set -u
conf=/etc/modprobe.d/claude-manager-balloon.conf
line='blacklist virtio_balloon'
if [ "$(cat "$conf" 2>/dev/null)" != "$line" ]; then
  printf '%s\n' "$line" > "$conf.tmp" && mv -f "$conf.tmp" "$conf"
fi
driver=/sys/bus/virtio/drivers/virtio_balloon
modprobe -r virtio_balloon 2>/dev/null
for device in "$driver"/virtio*; do
  [ -e "$device" ] && printf '%s' "${device##*/}" > "$driver/unbind"
done
! ls "$driver" 2>/dev/null | grep -q '^virtio'
"#;

/// Shell lines that report free blocks from 128 KiB (order 5) up instead of Linux's default
/// 2 MiB, so memory freed between cached files and kernel objects goes back too; on the Mac
/// that is eight of its 16 KiB pages (docs/instance.md, "Linux 釋放的記憶體"). Runtime state:
/// every boot needs it again.
macro_rules! set_reporting_order {
    () => {
        r#"order=/sys/module/page_reporting/parameters/page_reporting_order
[ "$(cat "$order" 2>/dev/null)" = 5 ] || echo 5 2>/dev/null > "$order"
"#
    };
}
pub(crate) use set_reporting_order;

/// Loads the driver, which starts reporting all free memory, and binds any balloon device
/// (virtio device 5) left unbound. A kernel that keeps the default granularity still reports.
pub(crate) const ON_SCRIPT: &str = concat!(
    r#"# cm-memory: reporting on
set -u
modprobe virtio_balloon || exit 1
"#,
    set_reporting_order!(),
    r#"driver=/sys/bus/virtio/drivers/virtio_balloon
for device in /sys/bus/virtio/devices/*; do
  [ "$(cat "$device/device" 2>/dev/null)" = 0x0005 ] || continue
  [ -e "$device/driver" ] || printf '%s' "${device##*/}" > "$driver/bind"
done
"#,
);

fn only_while_idle(inner: &Inner) -> bool {
    inner.hypervisor.caps().memory_return == MemoryReturn::WhileIdle
}

/// Off while anyone uses the account and from the start of every boot; left as it is while
/// memory is going back and this boot already has it settled.
pub(crate) async fn settle(inner: &Arc<Inner>, is_returning: bool) {
    if !only_while_idle(inner) {
        return;
    }
    let Ok(machine) = inner.ready_machine() else {
        return;
    };
    let is_settled = inner
        .reporting
        .lock()
        .await
        .is_some_and(|(generation, _)| generation == machine.generation);
    if !(is_returning && is_settled) {
        off(inner).await;
    }
}

/// Turns reporting off unless this boot already has it off. Never fails the caller.
pub(crate) async fn off(inner: &Arc<Inner>) {
    if !only_while_idle(inner) {
        return;
    }
    let Ok(machine) = inner.ready_machine() else {
        return;
    };
    let mut known = inner.reporting.lock().await;
    if *known == Some((machine.generation, false)) {
        return;
    }
    let is_off = switch(inner, &machine, OFF_SCRIPT, "off").await;
    *known = is_off.then_some((machine.generation, false));
}

/// Turns reporting on while the account is still idle; true when it is on (always, where it
/// never goes off).
pub(crate) async fn on(inner: &Arc<Inner>) -> bool {
    if !only_while_idle(inner) {
        return true;
    }
    let Ok(machine) = inner.ready_machine() else {
        return false;
    };
    let mut known = inner.reporting.lock().await;
    // A hold, a new session or output that arrived while this waited for the lock wins.
    let may_return = is_unheld(&inner.state.borrow(), &inner.activity.current())
        && inner.activity.output().is_returning();
    if !may_return {
        return false;
    }
    if *known == Some((machine.generation, true)) {
        return true;
    }
    let is_on = switch(inner, &machine, ON_SCRIPT, "on").await;
    // A failed switch may have done half of it: the next `off` runs the script again.
    *known = is_on.then_some((machine.generation, true));
    is_on
}

async fn switch(inner: &Inner, machine: &Machine, script: &str, label: &str) -> bool {
    let run = async {
        let client = machine.connected_client().await?;
        Ok::<_, crate::InstanceError>(client.run(script, RunOpts::sudo()).await?)
    };
    match tokio::time::timeout(SWITCH_TIMEOUT, run).await {
        Ok(Ok(output)) if output.status.is_success() => {
            tracing::info!(instance = %inner.spec.id, "free page reporting {label}");
            true
        }
        Ok(Ok(output)) => {
            tracing::warn!(
                instance = %inner.spec.id,
                detail = %excerpt(&output.stderr_text()),
                "could not turn free page reporting {label}"
            );
            false
        }
        Ok(Err(error)) => {
            tracing::warn!(instance = %inner.spec.id, %error, "could not turn free page reporting {label}");
            false
        }
        Err(_) => {
            tracing::warn!(instance = %inner.spec.id, "turning free page reporting {label} timed out");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_blacklists_unloads_and_checks_and_on_only_loads_the_balloon() {
        assert!(OFF_SCRIPT.contains("blacklist virtio_balloon"));
        assert!(OFF_SCRIPT.contains("modprobe -r virtio_balloon"));
        assert!(OFF_SCRIPT.trim_end().ends_with("grep -q '^virtio'"));
        assert!(ON_SCRIPT.contains("modprobe virtio_balloon"));
        assert!(!ON_SCRIPT.contains("modprobe.d"));
        assert!(ON_SCRIPT.contains("echo 5 2>/dev/null > \"$order\""));
        for script in [OFF_SCRIPT, ON_SCRIPT] {
            assert!(!script.contains("memory.reclaim"));
        }
    }
}
