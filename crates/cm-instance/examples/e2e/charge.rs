//! Guest memory QEMU touched itself counts once (scripts/macos/qemu-patches/0004): Linux reads
//! 1.5 GiB of files from its disk and keeps them cached, and Activity Monitor's figure for QEMU
//! (its physical footprint) stays near QEMU's dirty memory instead of exceeding it by the
//! cache. The files read back intact, and program memory keeps its contents, while QEMU maps
//! its view of guest RAM afresh. The same for the helper, whose shared-folder server writes
//! what Linux reads from a Mac folder into guest RAM (`cm_virtiofs`): its footprint stays put
//! while Linux reads a 768 MiB shared file three times (`cold_cache` may hand part of it back
//! meanwhile). About 5 minutes.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail};
use cm_instance::InstanceRuntime;

use crate::env::Env;
use crate::guest;
use crate::memory::footprint_mib;
use crate::timeline::Timeline;

const FILE: &str = "/var/tmp/cm-e2e-charge";
const FILE_MIB: u64 = 1536;
/// Two of QEMU's 10 s remap periods, and some slack.
const SETTLE: Duration = Duration::from_secs(25);
/// What may still count twice: what QEMU touched since its last remap.
const SLACK_MIB: u64 = 256;

/// Writes 1 GiB, each MiB tagged with its index, keeps it across three remaps while the files
/// are read again, and prints how many MiB read back wrong.
const HOLD: &str = r#"python3 -c '
import mmap, struct, time
MB = 1 << 20
n = 1024 * MB
m = mmap.mmap(-1, n)
pattern = lambda i: struct.pack("<QQ", 11, i) * (MB // 16)
for i in range(n // MB):
    m[i * MB:(i + 1) * MB] = pattern(i)
time.sleep(35)
print(sum(m[i * MB:(i + 1) * MB] != pattern(i) for i in range(n // MB)))
'"#;

pub async fn charge(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    let [qemu] = env.account_qemu()[..] else {
        bail!("expected exactly one QEMU started by this test");
    };
    let written = guest::root(
        runtime,
        &format!(
            "set -e
dd if=/dev/urandom of={FILE} bs=1M count={FILE_MIB} status=none
sync
sha256sum {FILE} > {FILE}.sum
echo 3 > /proc/sys/vm/drop_caches
cat {FILE} > /dev/null"
        ),
    )
    .await?;
    if !written.status.is_success() {
        bail!(
            "could not read the files into the cache: {}",
            written.stderr
        );
    }
    tokio::time::sleep(SETTLE).await;
    let (ledger, dirty, cached) = (
        footprint_mib(qemu)?,
        dirty_mib(qemu)?,
        cached_mib(runtime).await?,
    );
    env.report.check(
        "guest memory QEMU wrote counts once",
        ledger <= dirty + SLACK_MIB && cached >= FILE_MIB * 9 / 10,
        format!(
            "Activity Monitor {ledger} MiB, dirty {dirty} MiB, with {cached} MiB cached in Linux"
        ),
    );

    let reads = async {
        let mut failed = 0;
        for _ in 0..3 {
            let ran = guest::root(
                runtime,
                &format!("echo 3 > /proc/sys/vm/drop_caches && sha256sum -c --quiet {FILE}.sum"),
            )
            .await?;
            if !ran.status.is_success() {
                failed += 1;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        anyhow::Ok(failed)
    };
    let (failed, held) = tokio::join!(reads, guest::sh(runtime, HOLD));
    let (failed, held) = (failed?, held?);
    let wrong = held.stdout.trim().to_owned();
    env.report.check(
        "files and program memory stay intact while QEMU maps guest RAM afresh",
        failed == 0 && wrong == "0" && held.status.is_success(),
        format!("{failed} of 3 reads of {FILE_MIB} MiB failed their checksum; {wrong} of 1024 MiB held read back wrong"),
    );
    guest::root(runtime, &format!("rm -f {FILE} {FILE}.sum")).await?;
    shared_folder(env, runtime).await
}

const SHARED_MIB: u64 = 768;

async fn shared_folder(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let helper = env.helper_pid().context("no helper process")?;
    let folder = env.path(&format!("shares/charge {}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("data");
    let made = std::process::Command::new("dd")
        .args([
            "if=/dev/urandom",
            "bs=1048576",
            &format!("count={SHARED_MIB}"),
        ])
        .arg(format!("of={}", file.display()))
        .status()?;
    if !made.success() {
        bail!("could not write the shared file");
    }
    let expected = sha256(&file)?;
    runtime
        .set_projects(vec![crate::sharing::project(&folder, true)?])
        .await?;
    let quoted = cm_guest::quote(file.to_str().context("path")?);
    tokio::time::sleep(SETTLE).await;
    let (before, before_dirty) = (footprint_mib(helper)?, dirty_mib(helper)?);

    let mut sums = Vec::new();
    for _ in 0..3 {
        let ran = guest::root(
            runtime,
            &format!("echo 3 > /proc/sys/vm/drop_caches && sha256sum {quoted} | cut -d' ' -f1"),
        )
        .await?;
        sums.push(ran.stdout.trim().to_owned());
        tokio::time::sleep(Duration::from_secs(12)).await;
    }
    tokio::time::sleep(SETTLE).await;
    let (after, after_dirty) = (footprint_mib(helper)?, dirty_mib(helper)?);
    let cached = cached_mib(runtime).await?;
    let intact = sums.iter().all(|sum| *sum == expected);
    env.report.check(
        "shared-folder reads Linux keeps cached count once",
        after <= before + SLACK_MIB && intact,
        format!(
            "helper footprint {before} -> {after} MiB (dirty {before_dirty} -> {after_dirty} MiB) with {cached} MiB cached in Linux; {} of 3 reads matched the Mac's checksum",
            sums.iter().filter(|sum| **sum == expected).count()
        ),
    );
    runtime.set_projects(Vec::new()).await?;
    std::fs::remove_dir_all(&folder)?;
    Ok(())
}

fn sha256(path: &Path) -> anyhow::Result<String> {
    let ran = std::process::Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()?;
    let text = String::from_utf8_lossy(&ran.stdout);
    Ok(text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned())
}

/// QEMU's dirty memory, compressed included (`footprint --vmObjectDirty`): what it really costs.
pub fn dirty_mib(pid: u32) -> anyhow::Result<u64> {
    let ran = std::process::Command::new("footprint")
        .args(["--vmObjectDirty", &pid.to_string()])
        .output()
        .context("footprint")?;
    let text = String::from_utf8_lossy(&ran.stdout);
    parse_footprint(&text).with_context(|| format!("no footprint in: {text}"))
}

fn parse_footprint(text: &str) -> Option<u64> {
    let rest = text.split_once("Footprint: ")?.1;
    let mut words = rest.split_whitespace();
    let value = words.next()?.parse::<f64>().ok()?;
    let scale = match words.next()? {
        "B" => 1.0 / f64::from(1 << 20),
        "KB" => 1.0 / 1024.0,
        "MB" => 1.0,
        "GB" => 1024.0,
        _ => return None,
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((value * scale) as u64)
}

async fn cached_mib(runtime: &InstanceRuntime) -> anyhow::Result<u64> {
    let ran = guest::sh(runtime, "awk '/^Cached:/ { print $2 }' /proc/meminfo").await?;
    Ok(ran.stdout.trim().parse::<u64>().context("Cached")? >> 10)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_footprint_line_gives_the_dirty_total() {
        let text = "zsh [14371]: 64-bit    Footprint: 1488 KB (16384 bytes per page)\n";
        assert_eq!(super::parse_footprint(text), Some(1));
        assert_eq!(
            super::parse_footprint("x Footprint: 1.94 GB (16384"),
            Some(1986)
        );
        assert_eq!(super::parse_footprint("x Footprint: 653 MB ("), Some(653));
        assert_eq!(super::parse_footprint("nothing"), None);
    }
}
