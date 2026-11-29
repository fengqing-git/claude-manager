//! Readings of an account's VM on this computer, and the rates between two of them.

use std::time::Duration;

use cm_platform::{ProcessIdentity, ProcessUsage};
use cm_vm::DiskCounters;
use tokio::time::Instant;

/// One reading of the VM's host processes and root disk.
#[derive(Debug, Clone)]
pub(super) struct Reading {
    pub(super) at: Instant,
    /// The boot it belongs to.
    pub(super) generation: u64,
    /// The processes that could be read. Rates only compare readings of the same ones.
    pub(super) processes: Vec<ProcessIdentity>,
    /// Their processor time so far, added up.
    pub(super) cpu_time: Duration,
    /// Their memory, added up.
    pub(super) memory: u64,
    pub(super) disk: Option<DiskCounters>,
}

impl Reading {
    pub(super) fn new(
        at: Instant,
        generation: u64,
        disk: Option<DiskCounters>,
        processes: impl IntoIterator<Item = (ProcessIdentity, ProcessUsage)>,
    ) -> Self {
        let mut reading = Self {
            at,
            generation,
            processes: Vec::new(),
            cpu_time: Duration::ZERO,
            memory: 0,
            disk,
        };
        for (identity, usage) in processes {
            reading.processes.push(identity);
            reading.cpu_time = reading.cpu_time.saturating_add(usage.cpu_time);
            reading.memory = reading.memory.saturating_add(usage.memory);
        }
        reading
    }

    /// The memory of its processes; `None` when none could be read.
    pub(super) fn memory(&self) -> Option<u64> {
        (!self.processes.is_empty()).then_some(self.memory)
    }

    /// Whether `later` measures the same processes of the same boot.
    pub(super) fn is_continued_by(&self, later: &Self) -> bool {
        self.generation == later.generation
            && self.processes.len() == later.processes.len()
            && self.processes.iter().all(|process| {
                later
                    .processes
                    .iter()
                    .any(|other| other.is_same_process(process))
            })
    }

    pub(super) fn age(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.at)
    }
}

/// Per second between two readings; `None` where they cannot be compared.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Rates {
    /// Processor time per second of time: 1.0 is one core kept busy.
    pub(super) cpu_cores: Option<f64>,
    pub(super) disk_read: Option<u64>,
    pub(super) disk_write: Option<u64>,
}

pub(super) fn rates(earlier: &Reading, later: &Reading) -> Rates {
    let seconds = later.at.saturating_duration_since(earlier.at).as_secs_f64();
    if seconds <= 0.0 || !earlier.is_continued_by(later) {
        return Rates::default();
    }
    let cpu_cores = later
        .cpu_time
        .checked_sub(earlier.cpu_time)
        .filter(|_| !later.processes.is_empty())
        .map(|used| used.as_secs_f64() / seconds);
    let (disk_read, disk_write) = match (earlier.disk, later.disk) {
        (Some(before), Some(after)) => (
            per_second(before.read_bytes, after.read_bytes, seconds),
            per_second(before.written_bytes, after.written_bytes, seconds),
        ),
        _ => (None, None),
    };
    Rates {
        cpu_cores,
        disk_read,
        disk_write,
    }
}

/// Counters that went back (a disk that was reattached, say) give no rate.
fn per_second(before: u64, after: u64, seconds: f64) -> Option<u64> {
    let bytes = after.checked_sub(before)?;
    Some((bytes as f64 / seconds).round() as u64)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn process(pid: u32) -> ProcessIdentity {
        ProcessIdentity {
            pid,
            start_time_us: u64::from(pid) * 1000,
            executable: PathBuf::from(format!("/bin/p{pid}")),
            process_group: pid,
        }
    }

    fn used(cpu_ms: u64, memory: u64) -> ProcessUsage {
        ProcessUsage {
            cpu_time: Duration::from_millis(cpu_ms),
            memory,
        }
    }

    fn disk(read_bytes: u64, written_bytes: u64) -> Option<DiskCounters> {
        Some(DiskCounters {
            read_bytes,
            written_bytes,
        })
    }

    #[test]
    fn cores_are_processor_time_over_wall_time_summed_over_processes() {
        let start = Instant::now();
        let earlier = Reading::new(
            start,
            1,
            disk(1000, 0),
            [(process(1), used(100, 10)), (process(2), used(50, 20))],
        );
        let later = Reading::new(
            start + Duration::from_secs(2),
            1,
            disk(5000, 4096),
            [(process(2), used(1050, 30)), (process(1), used(2100, 40))],
        );
        let rates = rates(&earlier, &later);
        assert_eq!(rates.cpu_cores, Some(1.5));
        assert_eq!(rates.disk_read, Some(2000));
        assert_eq!(rates.disk_write, Some(2048));
        assert_eq!(later.memory(), Some(70));
    }

    #[test]
    fn another_boot_or_another_process_starts_over() {
        let start = Instant::now();
        let later_at = start + Duration::from_secs(1);
        let earlier = Reading::new(start, 1, disk(0, 0), [(process(1), used(0, 1))]);
        for later in [
            Reading::new(later_at, 2, disk(9, 9), [(process(1), used(500, 1))]),
            Reading::new(later_at, 1, disk(9, 9), [(process(3), used(500, 1))]),
            Reading::new(
                later_at,
                1,
                disk(9, 9),
                [(process(1), used(500, 1)), (process(3), used(5, 1))],
            ),
        ] {
            assert!(!earlier.is_continued_by(&later));
            assert_eq!(rates(&earlier, &later), Rates::default());
        }
        let reused = ProcessIdentity {
            start_time_us: 7,
            ..process(1)
        };
        let later = Reading::new(later_at, 1, disk(9, 9), [(reused, used(500, 1))]);
        assert!(!earlier.is_continued_by(&later));
    }

    #[test]
    fn counters_that_go_back_or_no_time_give_no_rate() {
        let start = Instant::now();
        let earlier = Reading::new(start, 1, disk(100, 100), [(process(1), used(500, 1))]);
        let later = Reading::new(
            start + Duration::from_secs(1),
            1,
            disk(50, 200),
            [(process(1), used(400, 1))],
        );
        let rates_back = rates(&earlier, &later);
        assert_eq!(rates_back.cpu_cores, None);
        assert_eq!(rates_back.disk_read, None);
        assert_eq!(rates_back.disk_write, Some(100));
        assert_eq!(rates(&earlier, &earlier), Rates::default());
        let without_disk = Reading::new(
            start + Duration::from_secs(1),
            1,
            None,
            [(process(1), used(600, 1))],
        );
        let partial = rates(&earlier, &without_disk);
        assert!(partial.cpu_cores.is_some());
        assert_eq!((partial.disk_read, partial.disk_write), (None, None));
    }

    #[test]
    fn a_reading_without_processes_has_no_cpu_or_memory() {
        let start = Instant::now();
        let none: [(ProcessIdentity, ProcessUsage); 0] = [];
        let earlier = Reading::new(start, 1, disk(0, 0), none.clone());
        let later = Reading::new(start + Duration::from_secs(1), 1, disk(10, 0), none);
        assert_eq!(later.memory(), None);
        let rates = rates(&earlier, &later);
        assert_eq!(rates.cpu_cores, None);
        assert_eq!(rates.disk_read, Some(10));
    }
}
