//! Keeps Linux's own background work small, every boot: packages update only when someone runs
//! apt (no helper waiting in memory, no timed downloads or upgrades through the account's
//! proxy), and the journal stays small (`cm_vm::seed::JOURNALD_DROP_IN`, which new accounts
//! already get from their seed). A package upgrade may turn the timers on again, so every boot
//! checks; nothing is restarted unless something changed. Where Linux hands freed memory back
//! all the time (`MemoryReturn::Always`), the balloon driver is also loaded and unblocked: earlier
//! Windows builds kept it from loading at boot while the account was in use. Runs once Linux is
//! ready, beside provisioning, and never holds up a boot or a session.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use cm_vm::MemoryReturn;

use crate::error::excerpt;
use crate::machine::Machine;
use crate::runtime::Inner;

const TIMEOUT: Duration = Duration::from_secs(60);
const APT_PERIODIC_PATH: &str = "/etc/apt/apt.conf.d/99-cm-periodic";
const APT_PERIODIC: &str =
    "APT::Periodic::Update-Package-Lists \"0\";\nAPT::Periodic::Unattended-Upgrade \"0\";";
const TIMED_UPDATES: [&str; 3] = [
    "unattended-upgrades.service",
    "apt-daily.timer",
    "apt-daily-upgrade.timer",
];

pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        tasks.run_until_cancelled(settle(&inner, &machine)).await;
    });
}

async fn settle(inner: &Inner, machine: &Machine) {
    let script = script(inner.hypervisor.caps().memory_return);
    let run = async {
        let client = machine.connected_client().await?;
        Ok::<_, crate::InstanceError>(client.run(&script, RunOpts::sudo()).await?)
    };
    match tokio::time::timeout(TIMEOUT, run).await {
        Ok(Ok(output)) if output.status.is_success() => {
            let changed = output
                .stdout_text()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !changed.is_empty() {
                tracing::info!(instance = %inner.spec.id, %changed, "quieted Linux's own background work");
            }
        }
        Ok(Ok(output)) => tracing::warn!(
            instance = %inner.spec.id,
            detail = %excerpt(&output.stderr_text()),
            "could not quiet Linux's own background work"
        ),
        Ok(Err(error)) => tracing::warn!(
            instance = %inner.spec.id,
            %error,
            "could not quiet Linux's own background work"
        ),
        Err(_) => tracing::warn!(
            instance = %inner.spec.id,
            "quieting Linux's own background work timed out"
        ),
    }
}

/// Undoes `free_page_reporting::OFF_SCRIPT` for good and binds the balloon if it is not.
const BALLOON_ON: &str = r#"conf=/etc/modprobe.d/claude-manager-balloon.conf
if [ -e "$conf" ]; then
    rm -f "$conf" && echo balloon-unblocked
fi
driver=/sys/bus/virtio/drivers/virtio_balloon
if ! ls "$driver" 2>/dev/null | grep -q '^virtio'; then
    modprobe virtio_balloon 2>/dev/null
    for device in /sys/bus/virtio/devices/*; do
        [ "$(cat "$device/device" 2>/dev/null)" = 0x0005 ] || continue
        [ -e "$device/driver" ] || printf '%s' "${device##*/}" > "$driver/bind" 2>/dev/null
    done
    echo balloon-loaded
fi
"#;

/// Prints what it changed, one word each.
fn script(memory_return: MemoryReturn) -> String {
    let quote = cm_guest::quote;
    let balloon = if memory_return == MemoryReturn::Always {
        BALLOON_ON
    } else {
        ""
    };
    format!(
        r#"# cm-upkeep
set -u
{balloon}
for unit in {units}; do
    if systemctl is-enabled --quiet "$unit" 2>/dev/null || systemctl is-active --quiet "$unit"; then
        systemctl disable --now "$unit" >/dev/null 2>&1 && echo "$unit"
    fi
done
periodic={periodic}
if [ "$(cat {periodic_path} 2>/dev/null)" != "$periodic" ]; then
    printf '%s\n' "$periodic" > {periodic_path} && echo apt-periodic
fi
journal={journal}
if [ "$(cat {journal_path} 2>/dev/null)" != "$journal" ]; then
    install -d -m 0755 "$(dirname {journal_path})"
    printf '%s\n' "$journal" > {journal_path}
    systemctl restart systemd-journald.service
    journalctl --vacuum-size=50M >/dev/null 2>&1
    echo journal
fi
exit 0
"#,
        units = TIMED_UPDATES.join(" "),
        periodic = quote(APT_PERIODIC),
        periodic_path = quote(APT_PERIODIC_PATH),
        journal = quote(cm_vm::seed::JOURNALD_DROP_IN.trim_end()),
        journal_path = quote(cm_vm::seed::JOURNALD_DROP_IN_PATH),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_turns_off_timed_updates_and_keeps_the_journal_small() {
        let script = script(MemoryReturn::Always);
        assert!(script.starts_with("# cm-upkeep\n"));
        assert!(script.contains(
            "for unit in unattended-upgrades.service apt-daily.timer apt-daily-upgrade.timer; do"
        ));
        assert!(script.contains("systemctl disable --now \"$unit\""));
        assert!(script.contains("APT::Periodic::Update-Package-Lists \"0\";"));
        assert!(script.contains("APT::Periodic::Unattended-Upgrade \"0\";"));
        assert!(script.contains("> '/etc/apt/apt.conf.d/99-cm-periodic'"));
        assert!(script.contains(&format!(
            "journal={}\n",
            cm_guest::quote(cm_vm::seed::JOURNALD_DROP_IN.trim_end())
        )));
        assert!(cm_vm::seed::JOURNALD_DROP_IN.contains("SystemMaxUse=50M\n"));
        assert!(script.contains("journalctl --vacuum-size=50M"));
        // Only a changed journal setting restarts journald.
        let check = script
            .find("if [ \"$(cat '/etc/systemd/journald.conf.d/50-cm.conf'")
            .unwrap();
        let restart = script
            .find("systemctl restart systemd-journald.service")
            .unwrap();
        assert!(check < restart);
        assert!(script.trim_end().ends_with("exit 0"));
    }

    #[test]
    fn where_memory_goes_back_all_the_time_the_balloon_is_unblocked_and_bound() {
        let always = script(MemoryReturn::Always);
        assert!(always.contains("rm -f \"$conf\" && echo balloon-unblocked"));
        assert!(always.contains("conf=/etc/modprobe.d/claude-manager-balloon.conf"));
        assert!(always.contains("modprobe virtio_balloon"));
        assert!(always.contains("> \"$driver/bind\""));
        let while_idle = script(MemoryReturn::WhileIdle);
        assert!(
            !while_idle.contains("virtio_balloon"),
            "free_page_reporting switches it there"
        );
    }
}
