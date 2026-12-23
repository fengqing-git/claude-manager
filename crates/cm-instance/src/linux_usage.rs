//! Linux's own view of its processors and memory, for the account's usage details. Asked only
//! while someone asks for it, at most once per period per account; callers in between, and
//! callers that arrive while it is being asked, share the last answer. Asking runs a few reads
//! of `/proc` over SSH, which is no session and never counts as activity.

use std::future::Future;
use std::time::Duration;

use cm_guest::RunOpts;
use tokio::time::Instant;

use crate::error::Result;
use crate::memory_trim::load_average;
use crate::runtime::Inner;

/// Linux gets this long to answer; a slower answer is given up and the previous one stands.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_OUTPUT: usize = 4096;
const MAX_LINES: usize = 16;
/// `user nice system idle iowait irq softirq steal`; `guest` and `guest_nice` are already in
/// `user` and `nice`.
const CPU_FIELDS: usize = 8;

const PROBE_SCRIPT: &str = "# cm-usage
head -n 1 /proc/stat
head -n 1 /proc/loadavg
grep -E '^(MemTotal|MemAvailable|Active\\(file\\)|Inactive\\(file\\)):' /proc/meminfo
";

/// What Linux says about itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinuxUsage {
    /// The share of its processors that were busy since its previous answer, 0 to 1; `None` on
    /// its first answer.
    pub cpu_busy: Option<f64>,
    /// How many programs ran, or waited for a processor or a disk, on average over the last
    /// minute; 0 when it did not say.
    pub load: f64,
    pub memory_total: u64,
    /// Total minus available: what it could not free at once.
    pub memory_used: u64,
    /// File pages it caches (active and inactive), which it gives up when programs need them.
    pub memory_cached: u64,
    /// When Linux gave this answer: callers get it again while later asks go unanswered.
    pub read_at: Instant,
}

/// The processor time counters of `/proc/stat`, in clock ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuTimes {
    total: u64,
    idle: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    cpu: CpuTimes,
    load: f64,
    memory_total: u64,
    memory_available: u64,
    memory_cached: u64,
}

/// One account's probe state.
#[derive(Default)]
pub(crate) struct LinuxProbe {
    state: tokio::sync::Mutex<Probed>,
}

#[derive(Default)]
struct Probed {
    /// The boot the rest belongs to; another boot starts over.
    generation: u64,
    /// When Linux was last asked, whether or not it answered.
    asked_at: Option<Instant>,
    last: Option<LinuxUsage>,
    /// The counters of the last answer, for the next one's busy share.
    cpu: Option<CpuTimes>,
}

impl LinuxProbe {
    /// The last answer, after asking `ask` when the last ask is `period` old or older.
    async fn read<F, A>(&self, generation: u64, period: Duration, ask: F) -> Option<LinuxUsage>
    where
        F: FnOnce() -> A,
        A: Future<Output = Option<Sample>>,
    {
        // Callers that arrive while Linux is asked wait here, then find the fresh answer.
        let mut probed = self.state.lock().await;
        if probed.generation != generation {
            *probed = Probed {
                generation,
                ..Probed::default()
            };
        }
        let now = Instant::now();
        if probed
            .asked_at
            .is_some_and(|asked| now.duration_since(asked) < period)
        {
            return probed.last;
        }
        probed.asked_at = Some(now);
        let Ok(Some(sample)) = tokio::time::timeout(PROBE_TIMEOUT, ask()).await else {
            return probed.last;
        };
        let cpu_busy = probed
            .cpu
            .and_then(|previous| busy_share(previous, sample.cpu));
        probed.cpu = Some(sample.cpu);
        probed.last = Some(LinuxUsage {
            cpu_busy,
            load: sample.load,
            memory_total: sample.memory_total,
            memory_used: sample.memory_total.saturating_sub(sample.memory_available),
            memory_cached: sample.memory_cached.min(sample.memory_total),
            read_at: Instant::now(),
        });
        probed.last
    }
}

/// Linux's view of itself, asked at most once per `period`; `None` until it first answers.
/// Fails with `NotRunning` unless Linux is ready; never boots it.
pub(crate) async fn read(inner: &Inner, period: Duration) -> Result<Option<LinuxUsage>> {
    let machine = inner.ready_machine()?;
    let ask = || async {
        let client = machine.client()?;
        let options = RunOpts {
            timeout: PROBE_TIMEOUT,
            max_output: MAX_OUTPUT,
            ..RunOpts::default()
        };
        match client.run(PROBE_SCRIPT, options).await {
            Ok(output) if output.status.is_success() && !output.truncated => {
                let sample = parse(&output.stdout_text());
                if sample.is_none() {
                    tracing::debug!(instance = %inner.spec.id, "Linux's usage could not be read");
                }
                sample
            }
            Ok(_) => None,
            Err(error) => {
                tracing::debug!(instance = %inner.spec.id, %error, "Linux did not say its usage");
                None
            }
        }
    };
    Ok(inner
        .linux_usage
        .read(machine.generation, period, ask)
        .await)
}

/// Reads the probe's output, which comes from Linux and is untrusted: only the first lines,
/// only plain numbers, and a reading that does not add up is none.
fn parse(text: &str) -> Option<Sample> {
    let (mut cpu, mut load) = (None, 0.0);
    let (mut total, mut available, mut cached) = (None, None, 0_u64);
    for line in text.lines().take(MAX_LINES) {
        if let Some(fields) = line.strip_prefix("cpu ") {
            cpu = cpu_times(fields);
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            load = load_average(line).unwrap_or(load);
            continue;
        };
        let Some(bytes) = kibibytes(value) else {
            continue;
        };
        match key {
            "MemTotal" => total = Some(bytes),
            "MemAvailable" => available = Some(bytes),
            "Active(file)" | "Inactive(file)" => cached = cached.saturating_add(bytes),
            _ => {}
        }
    }
    let memory_total = total.filter(|total| *total > 0)?;
    Some(Sample {
        cpu: cpu?,
        load,
        memory_total,
        memory_available: available?,
        memory_cached: cached,
    })
}

fn cpu_times(fields: &str) -> Option<CpuTimes> {
    let values: Vec<u64> = fields
        .split_whitespace()
        .take(CPU_FIELDS)
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    // `user nice system idle` at least; `iowait` counts as idle when it is there.
    if values.len() < 4 {
        return None;
    }
    let total = values
        .iter()
        .try_fold(0_u64, |sum, value| sum.checked_add(*value))?;
    let idle = values[3].checked_add(values.get(4).copied().unwrap_or(0))?;
    Some(CpuTimes { total, idle })
}

/// `  4027372 kB` in bytes.
fn kibibytes(value: &str) -> Option<u64> {
    let number = value.trim().strip_suffix("kB")?.trim_end();
    number.parse::<u64>().ok()?.checked_mul(1024)
}

/// The busy share between two readings of the counters; `None` when no time passed or the
/// counters went back.
fn busy_share(previous: CpuTimes, current: CpuTimes) -> Option<f64> {
    let total = current.total.checked_sub(previous.total)?;
    let idle = current.idle.checked_sub(previous.idle)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle) as f64 / total as f64;
    Some(busy.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const OUTPUT: &str = "cpu  100 5 50 800 45 0 0 0 0 0
8.25 6.10 3.05 9/412 31337
MemTotal:        4027372 kB
MemAvailable:    3000000 kB
Active(file):     100000 kB
Inactive(file):   200000 kB
";

    fn sample(total: u64, idle: u64) -> Sample {
        Sample {
            cpu: CpuTimes { total, idle },
            load: 1.5,
            memory_total: 4 << 30,
            memory_available: 3 << 30,
            memory_cached: 1 << 30,
        }
    }

    #[test]
    fn reads_the_processor_counters_and_memory() {
        assert_eq!(
            parse(OUTPUT),
            Some(Sample {
                cpu: CpuTimes {
                    total: 1000,
                    idle: 845,
                },
                load: 8.25,
                memory_total: 4_027_372 * 1024,
                memory_available: 3_000_000 * 1024,
                memory_cached: 300_000 * 1024,
            })
        );
    }

    #[test]
    fn readings_that_do_not_add_up_are_none() {
        let without = |needle: &str| {
            OUTPUT
                .lines()
                .filter(|line| !line.starts_with(needle))
                .collect::<Vec<_>>()
                .join("\n")
        };
        for text in [
            String::new(),
            without("cpu "),
            without("MemTotal"),
            without("MemAvailable"),
            OUTPUT.replace("cpu  100 5 50 800 45 0 0 0 0 0", "cpu  100 5 50"),
            OUTPUT.replace("100 5", "-100 5"),
            OUTPUT.replace("4027372 kB", "4027372 MB"),
            OUTPUT.replace("4027372", "0"),
            OUTPUT.replace("MemTotal:        4027372", "MemTotal: 18446744073709551615"),
            OUTPUT.replace("cpu  100", "cpu  18446744073709551615"),
        ] {
            assert_eq!(parse(&text), None, "{text}");
        }
        // Lines beyond the first few are not read.
        let late = format!("{}{OUTPUT}", "noise\n".repeat(MAX_LINES));
        assert_eq!(parse(&late), None);
        // Without file pages, nothing is cached.
        let uncached = parse(&without("Active(file)").replace("Inactive(file)", "Other"));
        assert_eq!(uncached.map(|sample| sample.memory_cached), Some(0));
        // Nor is it busy when it does not say how busy it is.
        let unsaid = parse(&without("8.25"));
        assert_eq!(unsaid.map(|sample| sample.load), Some(0.0));
    }

    #[test]
    fn a_per_processor_line_is_not_the_total() {
        let text = OUTPUT.replace("cpu  100", "cpu0 100");
        assert_eq!(parse(&text), None);
    }

    #[test]
    fn busy_share_is_the_time_not_idle_and_stays_within_bounds() {
        let at = |total, idle| CpuTimes { total, idle };
        assert_eq!(busy_share(at(1000, 800), at(1400, 900)), Some(0.75));
        assert_eq!(busy_share(at(1000, 800), at(1000, 800)), None);
        assert_eq!(busy_share(at(1000, 800), at(900, 800)), None);
        assert_eq!(busy_share(at(1000, 800), at(1100, 700)), None);
        // Idle growing faster than the total is no negative share.
        assert_eq!(busy_share(at(1000, 800), at(1100, 1000)), Some(0.0));
    }

    fn counted(
        asked: &Arc<AtomicUsize>,
        answer: Option<Sample>,
    ) -> impl FnOnce() -> std::future::Ready<Option<Sample>> {
        let asked = Arc::clone(asked);
        move || {
            asked.fetch_add(1, Ordering::SeqCst);
            std::future::ready(answer)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn asks_at_most_once_a_period_and_reports_the_busy_share() {
        let probe = LinuxProbe::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let period = Duration::from_secs(10);

        let first = probe
            .read(1, period, counted(&asked, Some(sample(1000, 800))))
            .await
            .unwrap();
        assert_eq!(first.cpu_busy, None);
        assert_eq!(first.load, 1.5);
        assert_eq!(first.memory_used, 1 << 30);
        assert_eq!(first.memory_cached, 1 << 30);

        tokio::time::advance(Duration::from_secs(9)).await;
        let repeated = probe
            .read(1, period, counted(&asked, Some(sample(9999, 0))))
            .await;
        assert_eq!(repeated, Some(first));
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        tokio::time::advance(Duration::from_secs(1)).await;
        let second = probe
            .read(1, period, counted(&asked, Some(sample(1400, 900))))
            .await
            .unwrap();
        assert_eq!(second.cpu_busy, Some(0.75));
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn callers_at_the_same_time_share_one_ask() {
        let probe = LinuxProbe::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let period = Duration::from_secs(10);
        let slow = |asked: &Arc<AtomicUsize>| {
            let asked = Arc::clone(asked);
            move || async move {
                asked.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_secs(1)).await;
                Some(sample(1000, 800))
            }
        };
        let (one, two) = tokio::join!(
            probe.read(1, period, slow(&asked)),
            probe.read(1, period, slow(&asked)),
        );
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert!(one.is_some());
        assert_eq!(one, two);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_linux_leaves_the_previous_answer() {
        let probe = LinuxProbe::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let period = Duration::from_secs(10);
        let silent = || std::future::pending::<Option<Sample>>();

        assert_eq!(probe.read(1, period, silent).await, None);
        tokio::time::advance(period).await;
        let first = probe
            .read(1, period, counted(&asked, Some(sample(1000, 800))))
            .await;
        tokio::time::advance(period).await;
        let started = Instant::now();
        let again = probe.read(1, period, silent).await;
        assert_eq!(again, first);
        assert_eq!(started.elapsed(), PROBE_TIMEOUT);
        assert!(
            again.unwrap().read_at < started,
            "it says when Linux last answered"
        );
        // An answer that could not be read is no answer either.
        tokio::time::advance(period).await;
        assert_eq!(probe.read(1, period, counted(&asked, None)).await, first);
    }

    #[tokio::test(start_paused = true)]
    async fn another_boot_starts_over() {
        let probe = LinuxProbe::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let period = Duration::from_secs(10);
        probe
            .read(1, period, counted(&asked, Some(sample(1000, 800))))
            .await;
        let rebooted = probe
            .read(2, period, counted(&asked, Some(sample(50, 40))))
            .await
            .unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert_eq!(rebooted.cpu_busy, None);
    }

    #[test]
    fn the_probe_only_reads() {
        assert!(PROBE_SCRIPT.starts_with("# cm-usage\n"));
        for line in PROBE_SCRIPT.lines().skip(1) {
            assert!(
                line.starts_with("head -n 1 /proc/") || line.starts_with("grep -E "),
                "{line}"
            );
        }
    }
}
