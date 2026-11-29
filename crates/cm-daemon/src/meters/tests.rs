use std::future::{Ready, ready};
use std::sync::atomic::AtomicUsize;

use cm_platform::{ProcessIdentity, ProcessUsage};
use cm_vm::DiskCounters;

use super::*;

fn qemu() -> ProcessIdentity {
    ProcessIdentity {
        pid: 7,
        start_time_us: 1,
        executable: PathBuf::from("/qemu-system-aarch64"),
        process_group: 7,
    }
}

type Read = Option<(Reading, (u32, u64))>;

/// A VM that keeps one core busy and reads 1 MiB from its disk per second.
fn busy_vm(started: Instant, reads: &AtomicUsize) -> impl Fn() -> Ready<Read> + '_ {
    move || {
        reads.fetch_add(1, Ordering::SeqCst);
        let now = Instant::now();
        let elapsed = now - started;
        let usage = ProcessUsage {
            cpu_time: elapsed,
            memory: 1 << 30,
        };
        let disk = DiskCounters {
            read_bytes: (elapsed.as_secs_f64() * MIB as f64) as u64,
            written_bytes: 0,
        };
        let reading = Reading::new(now, 1, Some(disk), [(qemu(), usage)]);
        ready(Some((reading, (4, 4096))))
    }
}

fn base_at(meters: &Meters, id: InstanceId) -> Option<Instant> {
    meters
        .with(id, |meter| {
            meter.previous.as_ref().map(|previous| previous.at)
        })
        .flatten()
}

#[tokio::test(start_paused = true)]
async fn the_first_reading_after_a_pause_measures_a_moment_of_its_own() {
    let meters = Meters::default();
    let id = InstanceId::generate();
    meters.touch(id, Instant::now());
    let reads = AtomicUsize::new(0);
    let started = Instant::now();

    let first = meters.machine(id, busy_vm(started, &reads)).await.unwrap();
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    assert_eq!(Instant::now() - started, FIRST_SPAN);
    assert_eq!(first.rates.cpu_cores, Some(1.0));
    assert_eq!(first.rates.disk_read, Some(MIB));
    assert_eq!(first.rates.disk_write, Some(0));
    assert_eq!(first.reading.memory(), Some(1 << 30));
    assert_eq!((first.cpus, first.memory_mib), (4, 4096));

    // Asked every two seconds: one reading each time, rates since the one before.
    tokio::time::advance(Duration::from_secs(2)).await;
    let polled = meters.machine(id, busy_vm(started, &reads)).await.unwrap();
    assert_eq!(reads.load(Ordering::SeqCst), 3);
    assert_eq!(polled.rates.cpu_cores, Some(1.0));
    assert_eq!(base_at(&meters, id), Some(Instant::now()));

    // A second client right after: the same rates, and the base stays.
    let base = base_at(&meters, id);
    tokio::time::advance(Duration::from_millis(50)).await;
    let crowded = meters.machine(id, busy_vm(started, &reads)).await.unwrap();
    assert_eq!(reads.load(Ordering::SeqCst), 4);
    assert_eq!(crowded.rates, polled.rates);
    assert_eq!(base_at(&meters, id), base);

    // After a pause, two readings again.
    tokio::time::advance(STALE_AFTER + Duration::from_secs(1)).await;
    let resumed = meters.machine(id, busy_vm(started, &reads)).await.unwrap();
    assert_eq!(reads.load(Ordering::SeqCst), 6);
    assert_eq!(resumed.rates.cpu_cores, Some(1.0));
}

#[tokio::test(start_paused = true)]
async fn a_vm_that_goes_away_between_readings_has_no_rates() {
    let meters = Meters::default();
    let id = InstanceId::generate();
    meters.touch(id, Instant::now());
    let reads = AtomicUsize::new(0);
    let started = Instant::now();
    let vm = busy_vm(started, &reads);
    let once = || {
        let is_first = reads.load(Ordering::SeqCst) == 0;
        if is_first { vm() } else { ready(None) }
    };
    let measured = meters.machine(id, once).await.unwrap();
    assert_eq!(measured.rates, Rates::default());
    assert_eq!(measured.reading.memory(), Some(1 << 30));
    assert_eq!(base_at(&meters, id), None);
    assert!(meters.machine(id, || ready(None)).await.is_none());
}

#[tokio::test(start_paused = true)]
async fn forgets_accounts_that_are_gone_or_not_asked_about() {
    let meters = Meters::default();
    let (kept, quiet, deleted) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let now = Instant::now();
    for id in [kept, quiet, deleted] {
        meters.touch(id, now);
    }
    let later = now + FORGET_AFTER;
    meters.touch(kept, later);
    meters.touch(deleted, later);
    meters.prune(later, |id| id != deleted);
    assert!(meters.with(kept, |_| ()).is_some());
    assert!(meters.with(quiet, |_| ()).is_none());
    assert!(meters.with(deleted, |_| ()).is_none());
    meters.forget(kept);
    assert!(meters.with(kept, |_| ()).is_none());
}

#[test]
fn an_account_that_does_not_run_shows_its_settings_only() {
    let usage = unmeasured(&Resources {
        cpus: 6,
        memory_mib: 8192,
        disk_gib: 64,
    });
    assert_eq!(usage.cpus, 6);
    assert_eq!(usage.memory_limit, 8 << 30);
    assert_eq!(usage.disk_size, 64 << 30);
    assert_eq!(
        (
            usage.cpu_cores,
            usage.memory,
            usage.disk_read,
            usage.disk_used
        ),
        (None, None, None, None)
    );
    assert!(usage.linux.is_none());
}
