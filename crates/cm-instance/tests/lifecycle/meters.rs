//! Usage readings of a running account: the VM's processes and disk counters, and Linux's own
//! view, asked at most once a period. None of it counts as activity, and none of it boots Linux.

use std::time::Duration;

use cm_instance::{InstanceError, StopMode};

use crate::fixture::Fixture;

const HOUR: Duration = Duration::from_secs(3600);

#[tokio::test]
async fn a_running_account_reports_its_processes_disk_and_linux_view() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.ready().await;
    let activity = *fixture.runtime.activity().borrow();

    let first = fixture.runtime.machine_usage().await.unwrap();
    let second = fixture.runtime.machine_usage().await.unwrap();
    let pids: Vec<u32> = first.processes.iter().map(|process| process.pid).collect();
    assert_eq!(pids, [std::process::id()]);
    assert_eq!((first.cpus, first.memory_mib), (2, 2048));
    assert_eq!(first.generation, second.generation);
    let (first_disk, second_disk) = (first.disk.unwrap(), second.disk.unwrap());
    assert_eq!(second_disk.read_bytes - first_disk.read_bytes, 1 << 20);
    assert!(fixture.runtime.disk_path().ends_with("vm/disk.img"));

    let linux = fixture.runtime.linux_usage(HOUR).await.unwrap().unwrap();
    assert_eq!(linux.cpu_busy, None);
    assert_eq!(linux.memory_total, 4 << 30);
    assert_eq!(linux.memory_used, 1 << 30);
    assert_eq!(linux.memory_cached, 384 << 20);
    assert_eq!(
        fixture.runtime.linux_usage(HOUR).await.unwrap(),
        Some(linux)
    );
    assert_eq!(fixture.hypervisor.os.lock().unwrap().usage_probes, 1);
    let again = fixture
        .runtime
        .linux_usage(Duration::ZERO)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again.cpu_busy, Some(0.25));
    assert_eq!(*fixture.runtime.activity().borrow(), activity);
}

#[tokio::test]
async fn a_stopped_account_has_no_readings_and_stays_stopped() {
    let fixture = Fixture::new().created().await;
    assert!(matches!(
        fixture.runtime.machine_usage().await,
        Err(InstanceError::NotRunning)
    ));
    assert!(matches!(
        fixture.runtime.linux_usage(HOUR).await,
        Err(InstanceError::NotRunning)
    ));
    assert_eq!(fixture.hypervisor.launches(), 0);

    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    fixture.runtime.ensure_ready().await.unwrap();
    fixture.runtime.machine_usage().await.unwrap();
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    assert!(matches!(
        fixture.runtime.machine_usage().await,
        Err(InstanceError::NotRunning)
    ));
}
