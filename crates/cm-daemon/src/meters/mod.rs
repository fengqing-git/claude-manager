//! `instance.usage`: what an account's Linux costs this computer now. Everything is read when a
//! client asks, and only then: no task samples it, Linux is never started or kept awake, and
//! nothing here counts as the account's activity. Each account keeps its last reading as the
//! base for the next one's rates, and forgets it once it stops or is not asked for a while.

mod capacity;
mod disk_space;
mod rates;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::{InstanceId, Resources};
use cm_proto::{
    ApiError, InstanceState, InstanceUsage, LINUX_USAGE_PERIOD_SECS, LinuxUsage, UsageQuery,
};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use self::capacity::Capacities;
pub(crate) use self::capacity::{LinuxCapacity, within_budget};
use self::disk_space::DiskState;
use self::rates::{Rates, Reading};
use crate::daemon::Daemon;
use crate::errors::Chain;
use crate::resolve;
use crate::runtime::real::RealAccount;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
/// A reading older than this is no base for rates: the first one after a pause measures a
/// moment of its own instead.
const STALE_AFTER: Duration = Duration::from_secs(10);
/// That moment.
const FIRST_SPAN: Duration = Duration::from_millis(250);
/// Readings closer than this (two clients asking at once) repeat the last rates rather than
/// divide by almost no time.
const MIN_SPAN: Duration = Duration::from_millis(200);
/// An account not asked about for this long is forgotten.
const FORGET_AFTER: Duration = Duration::from_secs(180);
/// How long a reply waits for a disk measurement it started; a slower one serves the next.
const DISK_WAIT: Duration = Duration::from_millis(300);

pub(crate) async fn get(daemon: &Daemon, query: UsageQuery) -> Result<InstanceUsage, ApiError> {
    let (instance, handle) = resolve::handle(daemon, &query.instance).await?;
    let mut usage = unmeasured(&instance.resources);
    let is_running = handle.with_status(|status| matches!(status.state, InstanceState::Running));
    let account = handle
        .account()
        .and_then(crate::runtime::Account::real)
        .filter(|_| is_running);
    let Some(account) = account else {
        daemon.meters.forget(instance.id);
        return Ok(usage);
    };
    daemon
        .meters
        .prune(Instant::now(), |id| daemon.instances.get(id).is_some());
    daemon
        .meters
        .read(instance.id, account, query.linux, &mut usage)
        .await;
    Ok(usage)
}

/// The account's own settings, with nothing measured.
fn unmeasured(resources: &Resources) -> InstanceUsage {
    InstanceUsage {
        cpu_cores: None,
        cpus: resources.cpus,
        memory: None,
        memory_limit: u64::from(resources.memory_mib) * MIB,
        disk_read: None,
        disk_write: None,
        disk_used: None,
        disk_size: u64::from(resources.disk_gib) * GIB,
        linux: None,
    }
}

/// What every account's meter remembers.
#[derive(Default)]
pub(crate) struct Meters {
    accounts: Mutex<HashMap<InstanceId, Meter>>,
    capacities: Capacities,
}

struct Meter {
    asked_at: Instant,
    /// The base for the next rates.
    previous: Option<Reading>,
    rates: Rates,
    disk: DiskState,
}

/// A reading of the running VM, with the rates up to it.
struct Measured {
    reading: Reading,
    rates: Rates,
    /// The processors and memory (MiB) this boot was given.
    cpus: u32,
    memory_mib: u64,
}

impl Meters {
    async fn read(
        self: &Arc<Self>,
        id: InstanceId,
        account: &Arc<RealAccount>,
        linux: bool,
        usage: &mut InstanceUsage,
    ) {
        self.touch(id, Instant::now());
        let measuring = self.measure_disk(id, account.disk_path());
        let disk_wait = async {
            if let Some(task) = measuring {
                let _ = tokio::time::timeout(DISK_WAIT, task).await;
            }
        };
        let linux_view = async {
            if !linux {
                return None;
            }
            let period = Duration::from_secs(LINUX_USAGE_PERIOD_SECS);
            account.linux_usage(period).await.unwrap_or_else(|error| {
                note_failure(&error);
                None
            })
        };
        let (measured, linux_view, ()) = tokio::join!(
            self.machine(id, || read_machine(account)),
            linux_view,
            disk_wait,
        );
        if let Some(measured) = measured {
            usage.cpus = measured.cpus;
            usage.memory_limit = measured.memory_mib.saturating_mul(MIB);
            usage.cpu_cores = measured.rates.cpu_cores;
            usage.memory = measured.reading.memory();
            usage.disk_read = measured.rates.disk_read;
            usage.disk_write = measured.rates.disk_write;
        }
        let disk = self.with(id, |meter| meter.disk.last()).unwrap_or_default();
        usage.disk_used = disk.used;
        usage.disk_size = disk.size.unwrap_or(usage.disk_size);
        usage.linux = linux_view.map(|view| LinuxUsage {
            cpu_busy: view.cpu_busy,
            memory_total: view.memory_total,
            memory_used: view.memory_used,
            memory_cached: view.memory_cached,
        });
    }

    /// A reading with rates since the previous one; when there is none to continue, two
    /// readings a moment apart.
    async fn machine<F, R>(&self, id: InstanceId, read: F) -> Option<Measured>
    where
        F: Fn() -> R,
        R: Future<Output = Option<(Reading, (u32, u64))>>,
    {
        let (first, (cpus, memory_mib)) = read().await?;
        let previous = self
            .with(id, |meter| {
                meter
                    .previous
                    .clone()
                    .map(|previous| (previous, meter.rates))
            })
            .flatten();
        let measured = |reading, rates| Measured {
            reading,
            rates,
            cpus,
            memory_mib,
        };
        if let Some((previous, last_rates)) = previous
            && previous.is_continued_by(&first)
            && previous.age(first.at) <= STALE_AFTER
        {
            if previous.age(first.at) < MIN_SPAN {
                return Some(measured(first, last_rates));
            }
            let rates = rates::rates(&previous, &first);
            self.remember(id, &first, rates);
            return Some(measured(first, rates));
        }
        tokio::time::sleep(FIRST_SPAN).await;
        let Some((second, _)) = read().await else {
            return Some(measured(first, Rates::default()));
        };
        let rates = rates::rates(&first, &second);
        self.remember(id, &second, rates);
        Some(measured(second, rates))
    }

    /// Starts measuring the disk unless a measurement is fresh or under way.
    fn measure_disk(self: &Arc<Self>, id: InstanceId, disk: PathBuf) -> Option<JoinHandle<()>> {
        let is_due = self.with(id, |meter| meter.disk.begin(Instant::now()))?;
        if !is_due {
            return None;
        }
        let meters = Arc::downgrade(self);
        Some(tokio::spawn(async move {
            let space = tokio::task::spawn_blocking(move || disk_space::measure(&disk))
                .await
                .unwrap_or_default();
            if let Some(meters) = meters.upgrade() {
                meters.with(id, |meter| meter.disk.finish(Instant::now(), space));
            }
        }))
    }

    fn touch(&self, id: InstanceId, now: Instant) {
        self.accounts()
            .entry(id)
            .or_insert_with(|| Meter {
                asked_at: now,
                previous: None,
                rates: Rates::default(),
                disk: DiskState::default(),
            })
            .asked_at = now;
    }

    fn remember(&self, id: InstanceId, reading: &Reading, rates: Rates) {
        self.with(id, |meter| {
            meter.previous = Some(reading.clone());
            meter.rates = rates;
        });
    }

    fn forget(&self, id: InstanceId) {
        self.accounts().remove(&id);
    }

    /// Forgets accounts that are gone or were not asked about for a while.
    fn prune(&self, now: Instant, exists: impl Fn(InstanceId) -> bool) {
        let known: Vec<InstanceId> = self.accounts().keys().copied().collect();
        let gone: Vec<InstanceId> = known.into_iter().filter(|id| !exists(*id)).collect();
        self.accounts().retain(|id, meter| {
            !gone.contains(id) && now.saturating_duration_since(meter.asked_at) < FORGET_AFTER
        });
    }

    fn with<T>(&self, id: InstanceId, change: impl FnOnce(&mut Meter) -> T) -> Option<T> {
        self.accounts().get_mut(&id).map(change)
    }

    fn accounts(&self) -> MutexGuard<'_, HashMap<InstanceId, Meter>> {
        // Each change leaves the map consistent, even if a holder panicked.
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The VM's processes and disk now, with the processors and memory it was given.
async fn read_machine(account: &RealAccount) -> Option<(Reading, (u32, u64))> {
    let machine = match account.machine_usage().await {
        Ok(machine) => machine,
        Err(cm_instance::InstanceError::NotRunning) => return None,
        Err(error) => {
            note_failure(&error);
            return None;
        }
    };
    let at = Instant::now();
    let processes = machine.processes.into_iter().filter_map(|identity| {
        match cm_platform::process_usage(&identity) {
            Ok(usage) => usage.map(|usage| (identity, usage)),
            Err(error) => {
                note_failure(&error);
                None
            }
        }
    });
    let reading = Reading::new(at, machine.generation, machine.disk, processes);
    Some((reading, (machine.cpus, machine.memory_mib)))
}

/// Readings that fail usually fail every time they are asked for, every few seconds: only the
/// first is logged.
fn note_failure(error: &(dyn std::error::Error + 'static)) {
    static HAS_LOGGED: AtomicBool = AtomicBool::new(false);
    if !HAS_LOGGED.swap(true, Ordering::Relaxed) {
        tracing::debug!(error = %Chain(error), "a usage reading failed; later ones are not logged");
    }
}

#[cfg(test)]
mod tests;
