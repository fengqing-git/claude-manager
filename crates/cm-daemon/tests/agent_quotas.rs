//! `host.usage` reads this computer.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_proto::{HostUsage, method};
use common::TestDaemon;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_usage_reads_this_computers_memory_and_processors() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let first: HostUsage = client.call::<method::HostUsageGet>(()).await.unwrap();
    assert!(first.memory_total >= 1 << 30);
    assert!(first.memory_available <= first.memory_total);
    assert!(first.memory_reserve >= 1 << 30 && first.memory_reserve <= 3 << 30);
    assert_eq!(first.agents_running, 0);
    assert_eq!(first.tasks_waiting_for_memory, 0);
    let second: HostUsage = client.call::<method::HostUsageGet>(()).await.unwrap();
    assert!(second.observed_at >= first.observed_at);
    if let Some(cpu) = second.cpu_percent {
        assert!((0.0..=100.0).contains(&cpu), "{cpu}");
    }
    daemon.stop().await;
}
