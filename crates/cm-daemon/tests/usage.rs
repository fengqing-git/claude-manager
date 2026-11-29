//! `instance.usage` against an in-process daemon: a stopped or simulated account shows its
//! settings and no figures, and an account on cm-instance's fake hypervisor (whose "QEMU" is
//! this test process) reports what it costs, without ever being kept from idling out.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use cm_client::Client;
use cm_model::Resources;
use cm_proto::method;
use cm_proto::{
    ErrorCode, InstanceState, InstanceTarget, InstanceUsage, PreferencesPatch, StartInstance,
    UsageQuery,
};
use common::real::RealDaemon;
use common::{TestDaemon, ready_instance};

const GIB: u64 = 1 << 30;

async fn usage(client: &Client, instance: &str, linux: bool) -> InstanceUsage {
    client
        .call::<method::InstanceUsageGet>(UsageQuery {
            instance: instance.into(),
            linux,
        })
        .await
        .unwrap()
}

async fn state(client: &Client, instance: &str) -> InstanceState {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: instance.into(),
        })
        .await
        .unwrap()
        .status
        .state
}

async fn start(client: &Client, instance: &str) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: instance.into(),
            wait: true,
        })
        .await
        .unwrap();
}

/// One minute lasts 100 ms in these tests; 0 never stops.
async fn idle_stop_minutes(client: &Client, minutes: u32) {
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(minutes),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
}

fn assert_unmeasured(usage: &InstanceUsage, resources: Resources) {
    assert_eq!(usage.cpu_cores, None);
    assert_eq!(usage.memory, None);
    assert_eq!((usage.disk_read, usage.disk_write), (None, None));
    assert_eq!(usage.disk_used, None);
    assert!(usage.linux.is_none());
    assert_eq!(usage.cpus, resources.cpus);
    assert_eq!(usage.memory_limit, u64::from(resources.memory_mib) << 20);
    assert_eq!(usage.disk_size, u64::from(resources.disk_gib) * GIB);
}

#[tokio::test]
async fn a_stopped_or_simulated_account_shows_its_settings_only() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let view = ready_instance(&client, "Idle").await;
    let name = view.instance.id.to_string();

    assert_unmeasured(&usage(&client, &name, true).await, view.instance.resources);
    assert_eq!(state(&client, &name).await, InstanceState::Stopped);

    start(&client, &name).await;
    assert_eq!(state(&client, &name).await, InstanceState::Running);
    assert_unmeasured(
        &usage(&client, "Idle", false).await,
        view.instance.resources,
    );
    daemon.stop().await;
}

#[tokio::test]
async fn an_unknown_account_is_not_found() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let error = client
        .call::<method::InstanceUsageGet>(UsageQuery {
            instance: "nobody".into(),
            linux: false,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    daemon.stop().await;
}

#[tokio::test]
async fn a_running_account_reports_what_it_costs_and_still_idles_out() {
    let (daemon, client, _) = RealDaemon::with_ready_accounts(&["Work"]).await;
    daemon.hypervisor.os.lock().unwrap().provisioned = true;
    idle_stop_minutes(&client, 0).await;
    start(&client, "Work").await;

    let first = usage(&client, "Work", true).await;
    assert!(
        first.cpu_cores.is_some_and(|cores| cores >= 0.0),
        "{first:?}"
    );
    assert!(first.memory.is_some_and(|memory| memory > 0), "{first:?}");
    // The fake disk moves 1 MiB of reads and 512 KiB of writes per reading.
    assert!(first.disk_read.is_some_and(|rate| rate > 0), "{first:?}");
    assert!(first.disk_write.is_some_and(|rate| rate > 0), "{first:?}");
    assert_eq!(
        first.disk_size,
        u64::from(Resources::DEFAULT.disk_gib) * GIB
    );
    assert_eq!(first.cpus, Resources::DEFAULT.cpus);
    let linux = first.linux.unwrap();
    assert_eq!(linux.cpu_busy, None);
    assert_eq!(linux.memory_total, 4 * GIB);
    assert_eq!(linux.memory_used, GIB);
    assert_eq!(linux.memory_cached, 384 << 20);

    // Asked again and again, the account still stops after a second of quiet.
    idle_stop_minutes(&client, 10).await;
    let started = Instant::now();
    let mut disk_used = first.disk_used;
    while state(&client, "Work").await == InstanceState::Running {
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "never idled out"
        );
        let polled = usage(&client, "Work", true).await;
        disk_used = disk_used.or(polled.disk_used);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The disk is a fresh clone of the base image: it shares nearly every block.
    assert!(disk_used.is_some_and(|used| used < GIB), "{disk_used:?}");
    // Linux was asked once in that time: at most once per period.
    assert_eq!(daemon.hypervisor.os.lock().unwrap().usage_probes, 1);

    tokio::time::timeout(Duration::from_secs(10), async {
        while state(&client, "Work").await != InstanceState::Stopped {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let stopped = usage(&client, "Work", true).await;
    assert_unmeasured(&stopped, Resources::DEFAULT);
    daemon.stop().await;
}
