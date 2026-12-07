//! Keeps what Linux holds on to close to what its programs use while the account is in use.
//! Without it, an account with a conversation or a terminal open never hands back its file cache
//! (`memory_trim` waits for the account to be quiet), and freed memory that Linux cannot report
//! stays with QEMU. Where free page reporting runs all the time (`MemoryReturn::Always`: macOS,
//! and Windows where QEMU refills given-back memory quickly), three things, measured on a 4 GiB
//! VM (docs/instance.md, "Linux 釋放的記憶體"):
//!
//! - Reporting granularity: Linux reports free blocks of at least 2 MiB by default, so memory
//!   freed between cached files and kernel objects stays put. [`REPORTING_ORDER`] (128 KiB, eight
//!   of the Mac's 16 KiB pages) reports most of it.
//! - Cold page cache: when more than [`COLD_LIMIT_MIB`] of the cache is inactive (read once and
//!   not used since), the kernel reclaims it through the root cgroup's `memory.reclaim` until
//!   [`COLD_KEEP_MIB`] remain. Files in use stay cached, program memory is never touched (Linux
//!   has no swap), and a file read again comes from the Mac's own cache of the disk image (the
//!   root disk is `cache=writeback`), which macOS drops whenever it needs the memory.
//! - Fragments: after a reclaim, or when more than [`FRAGMENTS_MIB`] is free in pieces smaller
//!   than the reporting granularity, the kernel compacts memory so those pieces become blocks it
//!   can report.
//!
//! Where reporting runs only while the account is quiet (`MemoryReturn::WhileIdle`, Windows 10),
//! memory freed in use stays with QEMU until then, but the cold cache still goes: Linux then
//! reuses the memory it freed for the next files it reads, instead of spreading its cache over
//! memory it never touched, which would join QEMU's working set for good. The working set stays
//! near what programs used at their peak plus the cache kept, instead of creeping towards the
//! whole guest. Nothing else runs there: no balloon is bound while the account is in use, the
//! reporting granularity is set when reporting goes on, and compaction would move pages into
//! memory Linux never touched.
//!
//! Each boot gets a check as soon as provisioning has settled, then one every [`CHECK_EVERY`].

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use cm_vm::MemoryReturn;

use crate::error::excerpt;
use crate::free_page_reporting::set_reporting_order;
use crate::runtime::Inner;
use crate::state::InstanceState;

pub(crate) const CHECK_EVERY: Duration = Duration::from_secs(2 * 60);
/// What `set_reporting_order!` sets; fragments below it are what compaction is for.
const REPORTING_ORDER: u32 = 5;
const COLD_LIMIT_MIB: u64 = 256;
const COLD_KEEP_MIB: u64 = 128;
const FRAGMENTS_MIB: u64 = 64;
/// A guest that does not answer is checked again next time.
const RUN_TIMEOUT: Duration = Duration::from_secs(60);

/// Prints the inactive file cache in KiB before and after when it reclaimed anything.
fn script(memory_return: MemoryReturn) -> String {
    let returns_now = memory_return == MemoryReturn::Always;
    let (needs_balloon, set_order, compacts) = if returns_now {
        (
            "ls /sys/bus/virtio/drivers/virtio_balloon/ 2>/dev/null | grep -q '^virtio' || exit 0\n",
            set_reporting_order!(),
            "1",
        )
    } else {
        ("", "", "0")
    };
    format!(
        r#"# cm-memory: cold cache
set -u
{needs_balloon}{set_order}reclaim=/sys/fs/cgroup/memory.reclaim
[ -w "$reclaim" ] || exit 0
cold_kib() {{ awk '/^Inactive\(file\):/ {{ print $2 + 0 }}' /proc/meminfo; }}
fragments_kib() {{ awk '{{ for (i = 5; i <= NF && i - 5 < {order}; i++) sum += $i * 2 ^ (i - 5) * 4 }} END {{ print sum + 0 }}' /proc/buddyinfo; }}
before=$(cold_kib)
steps=0
if [ "$before" -gt {limit} ]; then
  while [ "$steps" -lt 64 ] && [ "$(cold_kib)" -gt {keep} ]; do
    echo 32M 2>/dev/null > "$reclaim" || break
    steps=$((steps + 1))
    sleep 0.1
  done
fi
if [ {compacts} = 1 ] && {{ [ "$steps" -gt 0 ] || [ "$(fragments_kib)" -gt {fragments} ]; }}; then
  echo 1 > /proc/sys/vm/compact_memory
fi
[ "$steps" -gt 0 ] && echo "$before $(cold_kib)"
exit 0
"#,
        order = REPORTING_ORDER,
        limit = COLD_LIMIT_MIB * 1024,
        keep = COLD_KEEP_MIB * 1024,
        fragments = FRAGMENTS_MIB * 1024,
    )
}

pub(crate) async fn run(inner: Arc<Inner>) {
    let script = script(inner.hypervisor.caps().memory_return);
    let mut state = inner.state.subscribe();
    loop {
        tokio::select! {
            () = inner.shutdown.cancelled() => return,
            settled = state.wait_for(is_settled) => if settled.is_err() { return },
        }
        trim(&inner, &script).await;
        // A new boot needs the setting again at once; anything else waits for the next check.
        tokio::select! {
            () = inner.shutdown.cancelled() => return,
            () = tokio::time::sleep(CHECK_EVERY) => {}
            () = stopped(&mut state) => {}
        }
    }
}

fn is_settled(state: &InstanceState) -> bool {
    matches!(
        state,
        InstanceState::Ready { provisioning } if provisioning.is_settled()
    )
}

/// Returns once Linux is no longer ready (or the runtime is gone).
async fn stopped(state: &mut tokio::sync::watch::Receiver<InstanceState>) {
    let _ = state.wait_for(|state| !state.is_ready()).await;
}

async fn trim(inner: &Inner, script: &str) {
    let Some(client) = inner
        .ready_machine()
        .ok()
        .and_then(|machine| machine.client())
    else {
        return;
    };
    let ran = tokio::time::timeout(RUN_TIMEOUT, client.run(script, RunOpts::sudo())).await;
    match ran {
        Ok(Ok(output)) if output.status.is_success() => {
            if let Some((before, after)) = cold_kib(&output.stdout_text()) {
                tracing::info!(
                    instance = %inner.spec.id,
                    before_mib = before / 1024,
                    after_mib = after / 1024,
                    "returned cold page cache"
                );
            }
        }
        Ok(Ok(output)) => tracing::warn!(
            instance = %inner.spec.id,
            detail = %excerpt(&output.stderr_text()),
            "could not return cold page cache"
        ),
        Ok(Err(error)) => tracing::warn!(
            instance = %inner.spec.id,
            %error,
            "could not return cold page cache"
        ),
        Err(_) => tracing::warn!(
            instance = %inner.spec.id,
            "returning cold page cache timed out"
        ),
    }
}

/// The inactive file cache before and after, or `None` when nothing was reclaimed.
fn cold_kib(stdout: &str) -> Option<(u64, u64)> {
    let mut values = stdout.split_whitespace().map(str::parse::<u64>);
    match (values.next(), values.next(), values.next()) {
        (Some(Ok(before)), Some(Ok(after)), None) => Some((before, after)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_is_the_cold_cache_before_and_after() {
        assert_eq!(cold_kib("1048576 131072\n"), Some((1_048_576, 131_072)));
        assert_eq!(cold_kib(""), None);
        assert_eq!(cold_kib("1 2 3"), None);
    }

    #[test]
    fn the_script_reports_finer_reclaims_only_cold_cache_and_compacts_fragments() {
        let script = script(MemoryReturn::Always);
        assert!(script.starts_with("# cm-memory: cold cache\n"));
        assert!(script.contains("virtio_balloon"));
        assert!(script.contains("echo 5 2>/dev/null > \"$order\""));
        assert!(script.contains("/sys/fs/cgroup/memory.reclaim"));
        assert!(script.contains("Inactive\\(file\\)"));
        assert!(script.contains(&format!("\"$before\" -gt {} ]", 256 * 1024)));
        assert!(script.contains(&format!("\"$(cold_kib)\" -gt {} ]", 128 * 1024)));
        assert!(script.contains(&format!("\"$(fragments_kib)\" -gt {} ]", 64 * 1024)));
        assert!(script.contains("i - 5 < 5"));
        assert!(script.contains("echo 1 > /proc/sys/vm/compact_memory"));
        assert!(script.contains("if [ 1 = 1 ] && "));
        assert!(!script.contains("drop_caches"));
    }

    #[test]
    fn where_reporting_waits_for_quiet_only_the_cold_cache_goes() {
        let script = script(MemoryReturn::WhileIdle);
        assert!(script.starts_with("# cm-memory: cold cache\n"));
        assert!(
            !script.contains("virtio_balloon"),
            "no balloon is bound in use"
        );
        assert!(!script.contains("page_reporting_order"));
        assert!(script.contains("/sys/fs/cgroup/memory.reclaim"));
        assert!(script.contains(&format!("\"$before\" -gt {} ]", 256 * 1024)));
        assert!(script.contains(&format!("\"$(cold_kib)\" -gt {} ]", 128 * 1024)));
        assert!(
            script.contains("if [ 0 = 1 ] && "),
            "compaction would touch memory Linux never used"
        );
    }
}
