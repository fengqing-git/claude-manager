//! The readings behind the account's usage meters, on a real VM: the helper and its QEMU are
//! found, their processor time grows while Linux is busy, the root disk's counters grow with
//! what Linux reads and writes, and Linux's own view of itself parses. About half a minute.

use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_instance::{InstanceRuntime, MachineUsage};

use crate::env::Env;
use crate::guest;
use crate::timeline::Timeline;

const FILE: &str = "/var/tmp/cm-e2e-usage";
const FILE_MIB: u64 = 256;
const BUSY_SECS: u64 = 3;
const MIB: u64 = 1 << 20;

pub async fn usage(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    let first = runtime.machine_usage().await?;
    let pids: Vec<u32> = first.processes.iter().map(|process| process.pid).collect();
    let (helper, qemu) = (env.helper_pid(), env.account_qemu());
    let is_found = pids.len() == 2
        && helper.is_some_and(|helper| pids.contains(&helper))
        && qemu.len() == 1
        && pids.contains(&qemu[0]);
    env.report.check(
        "usage: the helper and its QEMU are found",
        is_found,
        format!("{pids:?}; helper {helper:?}, QEMU {qemu:?}"),
    );
    let (cpu_before, memory) = totals(&first)?;
    env.report.check(
        "usage: memory",
        memory > 0,
        format!(
            "{} MiB for helper and QEMU (Activity Monitor), {} MiB given",
            memory / MIB,
            first.memory_mib
        ),
    );

    let started = Instant::now();
    let busy = format!("timeout {BUSY_SECS} sh -c 'while :; do :; done'; true");
    guest::sh(runtime, &busy).await?;
    let elapsed = started.elapsed();
    let (cpu_after, _) = totals(&runtime.machine_usage().await?)?;
    let cores = cpu_after.saturating_sub(cpu_before).as_secs_f64() / elapsed.as_secs_f64();
    env.report.check(
        "usage: processor time grows while Linux is busy",
        cores >= 0.6,
        format!(
            "{cores:.2} cores over {:.1} s with one busy loop",
            elapsed.as_secs_f64()
        ),
    );

    let before = disk(runtime).await?;
    let started = Instant::now();
    let ran = guest::root(
        runtime,
        &format!(
            "set -e
dd if=/dev/urandom of={FILE} bs=1M count={FILE_MIB} oflag=direct status=none
dd if={FILE} of=/dev/null bs=1M iflag=direct status=none
rm -f {FILE}"
        ),
    )
    .await?;
    if !ran.status.is_success() {
        bail!("dd failed in Linux: {}", ran.stderr);
    }
    let seconds = started.elapsed().as_secs_f64();
    let after = disk(runtime).await?;
    let read = after.read_bytes.saturating_sub(before.read_bytes);
    let written = after.written_bytes.saturating_sub(before.written_bytes);
    env.report.check(
        "usage: disk counters grow with Linux's reads and writes",
        read >= FILE_MIB * MIB && written >= FILE_MIB * MIB,
        format!(
            "read {} MiB, wrote {} MiB in {seconds:.1} s ({:.0} / {:.0} MiB/s)",
            read / MIB,
            written / MIB,
            read as f64 / MIB as f64 / seconds,
            written as f64 / MIB as f64 / seconds,
        ),
    );

    let first_view = runtime
        .linux_usage(Duration::ZERO)
        .await?
        .context("Linux did not say how it is used")?;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let second_view = runtime
        .linux_usage(Duration::ZERO)
        .await?
        .context("Linux did not answer again")?;
    let is_sane = first_view.cpu_busy.is_none()
        && second_view
            .cpu_busy
            .is_some_and(|busy| (0.0..=1.0).contains(&busy))
        && second_view.memory_total > 0
        && second_view.memory_used <= second_view.memory_total
        && second_view.memory_cached <= second_view.memory_total;
    env.report.check(
        "usage: Linux's own view parses",
        is_sane,
        format!(
            "total {} MiB, used {} MiB, cached {} MiB, busy {:.0}%",
            second_view.memory_total / MIB,
            second_view.memory_used / MIB,
            second_view.memory_cached / MIB,
            second_view.cpu_busy.unwrap_or_default() * 100.0
        ),
    );
    Ok(())
}

/// Processor time and memory of the VM's processes, added up.
fn totals(usage: &MachineUsage) -> anyhow::Result<(Duration, u64)> {
    let mut cpu = Duration::ZERO;
    let mut memory = 0;
    for identity in &usage.processes {
        let reading = cm_platform::process_usage(identity)?
            .with_context(|| format!("process {} is gone", identity.pid))?;
        cpu += reading.cpu_time;
        memory += reading.memory;
    }
    Ok((cpu, memory))
}

async fn disk(runtime: &InstanceRuntime) -> anyhow::Result<cm_vm::DiskCounters> {
    runtime
        .machine_usage()
        .await?
        .disk
        .context("QEMU gave no disk counters")
}
