//! `host.usage`: what this computer has for agents' runs and accounts' Linux right now, the
//! lineup's "this computer" reading. Memory is read as the scheduler reads it
//! (`scheduler::host`); the processors' share is measured since the previous call, or over a
//! short moment when that was long ago.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_platform::CpuTimes;
use cm_proto::{ApiError, HostUsage};
use jiff::Timestamp;
use tokio::time::Instant;

use super::Team;
use super::scheduler::host::reserve;

/// A previous processor reading older than this is not compared against: the app stopped
/// asking for a while, and a share over that long says little about now.
const COMPARED_WITHIN: Duration = Duration::from_secs(15);
/// What a reading with nothing recent to compare against measures: a Mac's counters often
/// stand still for most of a second.
const MOMENT: Duration = Duration::from_secs(1);

/// The processors' times last read, and when.
#[derive(Debug, Default)]
pub(super) struct CpuReading(Mutex<Option<(Instant, CpuTimes)>>);

impl CpuReading {
    /// The share busy since the last reading, or over a short moment; `None` when the times
    /// cannot be read.
    async fn percent(&self) -> Option<f64> {
        let now = Instant::now();
        let earlier = {
            let last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            last.filter(|(at, _)| now.duration_since(*at) < COMPARED_WITHIN)
                .map(|(_, times)| times)
        };
        let earlier = match earlier {
            Some(times) => times,
            None => {
                let times = read_times().await?;
                tokio::time::sleep(MOMENT).await;
                times
            }
        };
        let times = read_times().await?;
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), times));
        times
            .percent_since(&earlier)
            .map(|share| (share * 10.0).round() / 10.0)
    }
}

async fn read_times() -> Option<CpuTimes> {
    tokio::task::spawn_blocking(cm_platform::cpu_times)
        .await
        .ok()?
        .ok()
}

impl Team {
    /// `host.usage`, without the crew's runs and waits, which it adds.
    pub(crate) async fn host_usage(&self) -> Result<HostUsage, ApiError> {
        let memory = self
            .linux
            .host_memory()
            .ok_or_else(|| ApiError::internal("this computer's memory could not be read"))?;
        Ok(HostUsage {
            memory_total: memory.total,
            memory_available: memory.available,
            memory_reserve: reserve(memory.total),
            cpu_percent: self.cpu.percent().await,
            agents_running: 0,
            tasks_waiting_for_memory: 0,
            observed_at: Timestamp::now(),
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::scheduler::host::HostMemory;
    use super::super::tests::fixture;
    use super::*;

    const GIB: u64 = 1 << 30;

    #[tokio::test]
    async fn reads_memory_as_the_scheduler_does() {
        let fixture = fixture().await;
        assert!(
            fixture.team.host_usage().await.is_err(),
            "memory that cannot be read is an error"
        );
        *fixture.linux.host_memory.lock().unwrap() = Some(HostMemory {
            available: 5 * GIB,
            total: 16 * GIB,
        });
        let usage = fixture.team.host_usage().await.unwrap();
        assert_eq!(usage.memory_total, 16 * GIB);
        assert_eq!(usage.memory_available, 5 * GIB);
        assert_eq!(usage.memory_reserve, reserve(16 * GIB));
        let again = fixture.team.host_usage().await.unwrap();
        assert!(again.observed_at >= usage.observed_at);
    }

    #[test]
    fn processor_shares_compare_two_readings() {
        let earlier = CpuTimes {
            busy: 100,
            total: 400,
        };
        let later = CpuTimes {
            busy: 150,
            total: 500,
        };
        assert_eq!(later.percent_since(&earlier), Some(50.0));
        assert_eq!(earlier.percent_since(&earlier), None, "no time passed");
        assert_eq!(earlier.percent_since(&later), None, "counters went back");
    }
}
