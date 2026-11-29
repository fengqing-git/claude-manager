//! Memory Linux frees goes back to the Mac (docs/instance.md, "Linux 釋放的記憶體"): QEMU's
//! footprint drops after Linux frees memory, is charged again when Linux reuses that memory,
//! which keeps every byte, and an idle account returns its page cache on its own. Up to 14
//! minutes, most of them waiting for the cache to go back.

use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_instance::InstanceRuntime;

use crate::env::Env;
use crate::guest;
use crate::timeline::Timeline;

/// Of the 2560 MiB Linux allocates and frees.
const RETURNED_MIB: u64 = 2048;
const SAMPLE_EVERY: Duration = Duration::from_millis(500);

const HOLD: &str = r#"python3 -c '
import mmap, time
n = 2560 << 20
m = mmap.mmap(-1, n)
for off in range(0, n, 1 << 20):
    m[off:off + (1 << 20)] = b"\x5a" * (1 << 20)
time.sleep(15)
'"#;

/// Writes 2560 MiB, each MiB tagged with its index, and prints how many MiB read back wrong.
const REUSE: &str = r#"python3 -c '
import mmap, struct, time
MB = 1 << 20
n = 2560 * MB
m = mmap.mmap(-1, n)
pattern = lambda i: struct.pack("<QQ", 7, i) * (MB // 16)
for i in range(n // MB):
    m[i * MB:(i + 1) * MB] = pattern(i)
time.sleep(60)
print(sum(m[i * MB:(i + 1) * MB] != pattern(i) for i in range(n // MB)))
'"#;

const CACHE_FILE: &str = "/var/tmp/cm-e2e-page-cache";

pub async fn memory(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    let [qemu] = env.account_qemu()[..] else {
        bail!("expected exactly one QEMU started by this test");
    };
    tokio::time::sleep(Duration::from_secs(10)).await;
    let baseline = footprint_mib(qemu)?;

    let (held, peak) = tokio::join!(
        guest::sh(runtime, HOLD),
        highest(qemu, Duration::from_secs(15))
    );
    held?;
    let peak = peak?;
    let freed = Instant::now();
    let returned = wait_for(qemu, Duration::from_secs(60), |now| {
        now + RETURNED_MIB <= peak
    })
    .await?;
    env.report.check(
        "memory Linux frees goes back to the Mac",
        peak >= baseline + RETURNED_MIB && returned.is_some(),
        format!(
            "QEMU footprint {baseline} MiB idle, {peak} MiB holding 2560 MiB, {} MiB {:.1} s after Linux freed it",
            footprint_mib(qemu)?,
            freed.elapsed().as_secs_f64()
        ),
    );

    let (reused, peak) = tokio::join!(
        guest::sh(runtime, REUSE),
        highest(qemu, Duration::from_secs(62))
    );
    let wrong = reused?.stdout.trim().to_owned();
    let peak = peak?;
    let freed = Instant::now();
    let returned = wait_for(qemu, Duration::from_secs(60), |now| {
        now + RETURNED_MIB <= peak
    })
    .await?;
    env.report.check(
        "reused memory keeps its contents and is charged again",
        wrong == "0" && peak >= baseline + RETURNED_MIB && returned.is_some(),
        format!(
            "{wrong} of 2560 MiB read back wrong; footprint {peak} MiB while in use, back to {} MiB {:.1} s after",
            footprint_mib(qemu)?,
            freed.elapsed().as_secs_f64()
        ),
    );

    let before = footprint_mib(qemu)?;
    let before_dirty = crate::charge::dirty_mib(qemu)?;
    let filled = guest::sh(
        runtime,
        &format!(
            "dd if=/dev/urandom of={CACHE_FILE} bs=1M count=1536 status=none && sync && cat {CACHE_FILE} > /dev/null"
        ),
    )
    .await?;
    if !filled.status.is_success() {
        bail!("could not fill the page cache: {}", filled.stderr);
    }
    // Dirty memory, at once: the footprint lags while QEMU charges reused pages again, and
    // `cold_cache` may hand the cache back within its two minutes.
    let cached = crate::charge::dirty_mib(qemu)?;
    let idle = Instant::now();
    let returned = wait_for(qemu, Duration::from_secs(12 * 60), |now| {
        now <= before + 256
    })
    .await?;
    // Cold cache goes back within minutes even in use (`cold_cache`); the rest once the
    // account has been idle for ten.
    env.report.check(
        "an idle account returns its page cache",
        cached >= before_dirty + 1024 && returned.is_some(),
        format!(
            "footprint {before} MiB before, dirty {before_dirty} -> {cached} MiB with 1.5 GiB cached, footprint {} MiB {:.0} s later",
            footprint_mib(qemu)?,
            idle.elapsed().as_secs_f64()
        ),
    );
    guest::sh(runtime, &format!("rm -f {CACHE_FILE}")).await?;
    Ok(())
}

/// QEMU's physical footprint, what Activity Monitor shows as its memory.
#[allow(unsafe_code)] // proc_pid_rusage fills a plain struct of counters.
pub fn footprint_mib(pid: u32) -> anyhow::Result<u64> {
    // SAFETY: an all-zero rusage_info_v4 is valid; the call writes at most its size.
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let pid = i32::try_from(pid).context("QEMU's pid")?;
    // SAFETY: the buffer is a live rusage_info_v4, the struct RUSAGE_INFO_V4 asks for.
    let result = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&raw mut info).cast::<libc::rusage_info_t>(),
        )
    };
    if result != 0 {
        bail!(
            "cannot read QEMU's memory: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(info.ri_phys_footprint >> 20)
}

async fn highest(pid: u32, period: Duration) -> anyhow::Result<u64> {
    let started = Instant::now();
    let mut highest = 0;
    while started.elapsed() < period {
        highest = highest.max(footprint_mib(pid)?);
        tokio::time::sleep(SAMPLE_EVERY).await;
    }
    Ok(highest)
}

/// How long until `done` holds for the footprint, or `None` after `limit`.
async fn wait_for(
    pid: u32,
    limit: Duration,
    done: impl Fn(u64) -> bool,
) -> anyhow::Result<Option<Duration>> {
    let started = Instant::now();
    while started.elapsed() < limit {
        if done(footprint_mib(pid)?) {
            return Ok(Some(started.elapsed()));
        }
        tokio::time::sleep(SAMPLE_EVERY).await;
    }
    Ok(None)
}
