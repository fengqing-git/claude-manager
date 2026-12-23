//! Gives Linux's page cache back to the host while the account is quiet. Linux keeps every file
//! it has read cached for as long as it runs, and free page reporting only returns memory that
//! is free. Once the account has been quiet for `TRIM_AFTER` (provisioning settled, no holds,
//! no session at work on a task, and no session opened, closed or printed anything; with
//! sessions open, Linux must not be busy either), the kernel reclaims its oldest page cache
//! through the root cgroup's `memory.reclaim`; free page reporting then hands the freed memory
//! to the host. Once per quiet stretch, and only when the balloon is there to take it. Where
//! reporting runs only while quiet (`free_page_reporting`), it goes on just before the trim and
//! off again at the first output or other activity, which also cuts a running trim short.
//!
//! Timers use Tokio's monotonic clock, which does not advance while the Mac sleeps.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use tokio::time::Instant;

use crate::error::excerpt;
use crate::free_page_reporting;
use crate::idle::is_unheld;
use crate::runtime::Inner;

const TRIM_AFTER: Duration = Duration::from_secs(10 * 60);

/// Reclaims in 64 MiB steps down to 256 MiB of file cache; stops early when the kernel cannot
/// reclaim more. Then compacts memory, so the freed pieces form blocks Linux can report (on
/// Windows that took about 5 s and returned another 0.15 GiB). Prints the file cache in KiB
/// before and after.
const TRIM_SCRIPT: &str = r#"# cm-memory: idle trim
set -u
ls /sys/bus/virtio/drivers/virtio_balloon/ 2>/dev/null | grep -q '^virtio' || exit 0
reclaim=/sys/fs/cgroup/memory.reclaim
[ -w "$reclaim" ] || exit 0
file_kib() { awk '/^(Active|Inactive)\(file\):/ { sum += $2 } END { print sum + 0 }' /proc/meminfo; }
before=$(file_kib)
steps=0
while [ "$steps" -lt 64 ] && [ "$(file_kib)" -gt 262144 ]; do
  echo 64M 2>/dev/null > "$reclaim" || break
  steps=$((steps + 1))
  sleep 0.1
done
[ "$steps" -gt 0 ] && echo 1 2>/dev/null > /proc/sys/vm/compact_memory
echo "$before $(file_kib)"
"#;

/// Linux busier than this (its one-minute load average) is not quiet, whatever its sessions
/// printed: a build or a test run can go a long while without output.
const BUSY_LOAD: f64 = 0.5;
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) async fn run(inner: Arc<Inner>) {
    let mut state = inner.state.subscribe();
    let mut activity = inner.activity.subscribe();
    let output = inner.activity.output();
    // A change of state or of who uses the account starts the countdown again.
    let mut changed_at = Instant::now();
    loop {
        let current = state.borrow_and_update().clone();
        let counts = *activity.borrow_and_update();
        let is_unheld = is_unheld(&current, &counts);
        if !is_unheld {
            output.stop_returning();
        }
        if current.is_ready() {
            free_page_reporting::settle(&inner, is_unheld && output.is_returning()).await;
        }
        let deadline = changed_at.max(output.last()) + TRIM_AFTER;
        let timer = async {
            if is_unheld {
                tokio::time::sleep_until(deadline).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = inner.shutdown.cancelled() => return,
            changed = state.changed() => if changed.is_err() { return } else { changed_at = Instant::now() },
            changed = activity.changed() => if changed.is_err() { return } else { changed_at = Instant::now() },
            () = timer => {
                // Output since the countdown began moved the deadline.
                if output.last() + TRIM_AFTER > Instant::now() {
                    continue;
                }
                // A task works however long it stays silent; it counts as output once it ends.
                if output.has_tasks() || (counts.sessions > 0 && is_busy(&inner).await) {
                    output.record();
                    continue;
                }
                output.start_returning();
                free_page_reporting::on(&inner).await;
                tokio::select! {
                    () = trim(&inner) => {}
                    () = inner.shutdown.cancelled() => return,
                    changed = state.changed() => if changed.is_err() { return } else { changed_at = Instant::now(); continue },
                    changed = activity.changed() => if changed.is_err() { return } else { changed_at = Instant::now(); continue },
                    () = output.resumed() => continue,
                }
                // Once per quiet stretch: the next change or output starts a new countdown.
                tokio::select! {
                    () = inner.shutdown.cancelled() => return,
                    changed = state.changed() => if changed.is_err() { return } else { changed_at = Instant::now() },
                    changed = activity.changed() => if changed.is_err() { return } else { changed_at = Instant::now() },
                    () = output.resumed() => {}
                }
            }
        }
    }
}

/// Whether Linux is working although its sessions are quiet; true when it cannot tell.
async fn is_busy(inner: &Inner) -> bool {
    let Some(client) = inner
        .ready_machine()
        .ok()
        .and_then(|machine| machine.client())
    else {
        return true;
    };
    let ran = tokio::time::timeout(LOAD_TIMEOUT, client.run(LOAD_SCRIPT, RunOpts::default())).await;
    let load = match ran {
        Ok(Ok(output)) if output.status.is_success() => load_average(&output.stdout_text()),
        _ => None,
    };
    load.is_none_or(|load| load >= BUSY_LOAD)
}

const LOAD_SCRIPT: &str = "cat /proc/loadavg\n";

/// The one-minute load average from `/proc/loadavg`.
pub(crate) fn load_average(text: &str) -> Option<f64> {
    text.split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()
        .filter(|load| load.is_finite() && *load >= 0.0)
}

async fn trim(inner: &Arc<Inner>) {
    let Some(client) = inner
        .ready_machine()
        .ok()
        .and_then(|machine| machine.client())
    else {
        return;
    };
    match client.run(TRIM_SCRIPT, RunOpts::sudo()).await {
        Ok(output) if output.status.is_success() => {
            if let Some((before, after)) = cache_kib(&output.stdout_text()) {
                tracing::info!(
                    instance = %inner.spec.id,
                    before_mib = before / 1024,
                    after_mib = after / 1024,
                    "returned idle page cache"
                );
            }
        }
        Ok(output) => tracing::warn!(
            instance = %inner.spec.id,
            detail = %excerpt(&output.stderr_text()),
            "could not return idle page cache"
        ),
        Err(error) => tracing::warn!(
            instance = %inner.spec.id,
            %error,
            "could not return idle page cache"
        ),
    }
}

/// The file cache before and after, or `None` when the script did nothing.
fn cache_kib(stdout: &str) -> Option<(u64, u64)> {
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
    fn the_load_is_the_first_field_of_loadavg() {
        assert_eq!(load_average("0.12 0.30 0.25 2/123 4567\n"), Some(0.12));
        assert_eq!(load_average("3.50 1.00 0.50 5/200 1\n"), Some(3.5));
        assert_eq!(load_average(""), None);
        assert_eq!(load_average("nan 1 1"), None);
        assert_eq!(load_average("-1 1 1"), None);
    }

    #[test]
    fn the_report_is_the_cache_before_and_after() {
        assert_eq!(cache_kib("1048576 262144\n"), Some((1_048_576, 262_144)));
        assert_eq!(cache_kib(""), None);
        assert_eq!(cache_kib("1 2 3"), None);
        assert_eq!(cache_kib("x 2"), None);
    }

    #[test]
    fn the_script_only_reclaims_through_the_cgroup_and_needs_the_balloon() {
        assert!(TRIM_SCRIPT.contains("virtio_balloon"));
        assert!(TRIM_SCRIPT.contains("/sys/fs/cgroup/memory.reclaim"));
        assert!(TRIM_SCRIPT.contains("echo 1 2>/dev/null > /proc/sys/vm/compact_memory"));
        assert!(!TRIM_SCRIPT.contains("drop_caches"));
    }
}
