use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::monitoring::plugins::cache::tests::{Packages, plugin};
use crate::monitoring::plugins::package::testing::minimal;

/// A Linux that keeps plugin records the way the helper does, and logs what it was asked.
#[derive(Default)]
struct Linux {
    records: Mutex<Vec<InstalledPlugin>>,
    calls: Mutex<Vec<String>>,
    /// Plugin names whose install script fails with exit code 1.
    failing: Mutex<Vec<String>>,
    /// Plugin names whose package Linux refuses.
    refusing: Mutex<Vec<String>>,
    failing_uninstall: AtomicBool,
    is_unreachable: AtomicBool,
    is_stopped: AtomicBool,
}

impl Linux {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn record(&self, plugin: &Plugin, state: PluginState) {
        self.records.lock().unwrap().push(InstalledPlugin {
            id: plugin.id,
            name: plugin.name.clone(),
            sha256: plugin.sha256.clone(),
            state,
            exit_code: Some(0),
            output: String::new(),
        });
    }

    fn check(&self) -> Result<(), ApiError> {
        if self.is_stopped.load(Ordering::SeqCst) {
            return Err(ApiError::new(ErrorCode::InstanceNotRunning, "stopped"));
        }
        if self.is_unreachable.load(Ordering::SeqCst) {
            return Err(ApiError::new(ErrorCode::GuestUnreachable, "no answer"));
        }
        Ok(())
    }
}

impl Host for Arc<Linux> {
    async fn installed(&self) -> Result<Vec<InstalledPlugin>, ApiError> {
        self.calls.lock().unwrap().push("status".into());
        self.check()?;
        Ok(self.records.lock().unwrap().clone())
    }

    async fn install(&self, package: &PluginPackage) -> Result<InstallOutcome, ApiError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("install {}", package.name));
        self.check()?;
        if self.refusing.lock().unwrap().contains(&package.name) {
            return Err(ApiError::invalid_request(
                "receiver plugin install failed inside Linux: refused: install.sh is missing",
            ));
        }
        let is_failing = self.failing.lock().unwrap().contains(&package.name);
        let mut records = self.records.lock().unwrap();
        records.retain(|record| record.id != package.id);
        let output = "Installing…\nsystemctl: not found\n".to_owned();
        records.push(InstalledPlugin {
            id: package.id,
            name: package.name.clone(),
            sha256: package.sha256.clone(),
            state: if is_failing {
                PluginState::Failed
            } else {
                PluginState::Installed
            },
            exit_code: Some(i32::from(is_failing)),
            output: output.clone(),
        });
        Ok(if is_failing {
            InstallOutcome::Failed {
                exit_code: Some(1),
                output,
            }
        } else {
            InstallOutcome::Installed
        })
    }

    async fn remove(&self, id: Uuid) -> Result<RemoveOutcome, ApiError> {
        let name = self
            .records
            .lock()
            .unwrap()
            .iter()
            .find(|record| record.id == id)
            .map_or_else(|| id.to_string(), |record| record.name.clone());
        self.calls.lock().unwrap().push(format!("remove {name}"));
        self.check()?;
        self.records
            .lock()
            .unwrap()
            .retain(|record| record.id != id);
        Ok(if self.failing_uninstall.load(Ordering::SeqCst) {
            RemoveOutcome::UninstallFailed {
                exit_code: Some(3),
                output: "nope\n".into(),
            }
        } else {
            RemoveOutcome::Removed
        })
    }
}

struct Setup {
    linux: Arc<Linux>,
    packages: Arc<Packages>,
    cache: Cache<Arc<Packages>>,
    _data: tempfile::TempDir,
}

fn setup() -> Setup {
    let data = tempfile::tempdir().unwrap();
    let packages = Arc::new(Packages::default());
    Setup {
        linux: Arc::new(Linux::default()),
        cache: Cache::new(data.path(), Arc::clone(&packages)),
        packages,
        _data: data,
    }
}

impl Setup {
    /// A plugin the server offers for download.
    fn offer(&self, name: &str, script: &str) -> Plugin {
        let zip = minimal(script);
        let id = Uuid::new_v4();
        self.packages.zips.lock().unwrap().push((id, zip.clone()));
        plugin(id, name, &zip, &[])
    }

    /// A new version of `plugin`, same id.
    fn upgrade(&self, plugin: &Plugin, script: &str) -> Plugin {
        let zip = minimal(script);
        let mut zips = self.packages.zips.lock().unwrap();
        zips.retain(|(id, _)| *id != plugin.id);
        zips.push((plugin.id, zip.clone()));
        super::super::cache::tests::plugin(plugin.id, &plugin.name, &zip, &[])
    }

    fn job(&self, desired: Vec<Plugin>) -> Job<Arc<Linux>> {
        Job {
            instance: InstanceId::generate(),
            generation: 1,
            host: Arc::clone(&self.linux),
            desired,
            may_remove: true,
            stop: CancellationToken::new(),
        }
    }

    /// Runs `job`: what Linux may still hold, and every set of rows shown, in order.
    async fn adjust(
        &self,
        job: &Job<Arc<Linux>>,
    ) -> (Option<bool>, Vec<Vec<(String, ReceiverPluginState)>>) {
        let shown = Mutex::new(Vec::new());
        let tell = |kind| {
            if let NewsKind::Rows(rows) = kind {
                let rows = rows
                    .into_iter()
                    .map(|row: ReceiverPluginStatus| (row.name, row.state))
                    .collect();
                shown.lock().unwrap().push(rows);
            }
        };
        let may_hold = adjust(job, &self.cache, &tell).await;
        (may_hold, shown.into_inner().unwrap())
    }
}

fn rows(list: &[(&str, ReceiverPluginState)]) -> Vec<(String, ReceiverPluginState)> {
    list.iter()
        .map(|(name, state)| ((*name).to_owned(), *state))
        .collect()
}

use ReceiverPluginState::{Failed, Installed, Installing, Removing};

#[tokio::test]
async fn installs_missing_plugins_in_the_lists_order() {
    let setup = setup();
    let first = setup.offer("first", "echo 1\n");
    let second = setup.offer("second", "echo 2\n");
    let (may_hold, shown) = setup.adjust(&setup.job(vec![first, second])).await;
    assert_eq!(
        setup.linux.calls(),
        ["status", "install first", "install second"]
    );
    assert_eq!(
        shown,
        [
            rows(&[("first", Installing), ("second", Installing)]),
            rows(&[("first", Installed), ("second", Installing)]),
            rows(&[("first", Installed), ("second", Installed)]),
        ]
    );
    assert_eq!(may_hold, Some(true));
}

#[tokio::test]
async fn leaves_installed_plugins_alone_and_upgrades_changed_ones() {
    let setup = setup();
    let kept = setup.offer("kept", "echo 1\n");
    let old = setup.offer("changed", "echo old\n");
    setup.linux.record(&kept, PluginState::Installed);
    setup.linux.record(&old, PluginState::Installed);
    let new = setup.upgrade(&old, "echo new\n");
    assert_ne!(new.sha256, old.sha256);
    let (_, shown) = setup.adjust(&setup.job(vec![kept, new.clone()])).await;
    assert_eq!(setup.linux.calls(), ["status", "install changed"]);
    assert_eq!(
        shown.last().unwrap(),
        &rows(&[("kept", Installed), ("changed", Installed)])
    );
    let records = setup.linux.records.lock().unwrap().clone();
    assert!(
        records
            .iter()
            .any(|record| record.id == new.id && record.sha256 == new.sha256)
    );
}

#[tokio::test]
async fn retries_a_package_whose_install_failed_before() {
    let setup = setup();
    let plugin = setup.offer("flaky", "echo 1\n");
    setup.linux.record(&plugin, PluginState::Failed);
    setup.adjust(&setup.job(vec![plugin])).await;
    assert_eq!(setup.linux.calls(), ["status", "install flaky"]);
}

#[tokio::test]
async fn removes_unwanted_plugins_before_installing() {
    let setup = setup();
    let gone = setup.offer("gone", "echo 1\n");
    let wanted = setup.offer("wanted", "echo 2\n");
    setup.linux.record(&gone, PluginState::Installed);
    let (may_hold, shown) = setup.adjust(&setup.job(vec![wanted])).await;
    assert_eq!(
        setup.linux.calls(),
        ["status", "remove gone", "install wanted"]
    );
    assert_eq!(
        shown,
        [
            rows(&[("wanted", Installing), ("gone", Removing)]),
            rows(&[("wanted", Installing)]),
            rows(&[("wanted", Installed)]),
        ]
    );
    assert_eq!(may_hold, Some(true));
}

#[tokio::test]
async fn removes_everything_when_nothing_is_wanted() {
    let setup = setup();
    let first = setup.offer("first", "echo 1\n");
    let second = setup.offer("second", "echo 2\n");
    setup.linux.record(&first, PluginState::Installed);
    setup.linux.record(&second, PluginState::Failed);
    setup.linux.failing_uninstall.store(true, Ordering::SeqCst);
    let (may_hold, shown) = setup.adjust(&setup.job(Vec::new())).await;
    assert_eq!(
        setup.linux.calls(),
        ["status", "remove first", "remove second"]
    );
    assert_eq!(shown.last().unwrap(), &rows(&[]));
    assert_eq!(
        may_hold,
        Some(false),
        "a failing uninstall.sh still removes"
    );
    assert_eq!(setup.packages.downloads.lock().unwrap().len(), 0);

    let (may_hold, _) = setup.adjust(&setup.job(Vec::new())).await;
    assert_eq!(may_hold, Some(false));
}

#[tokio::test]
async fn keeps_unwanted_plugins_when_the_list_may_not_remove_and_still_installs() {
    let setup = setup();
    let kept = setup.offer("kept", "echo 1\n");
    let broken = setup.offer("broken", "exit 1\n");
    let wanted = setup.offer("wanted", "echo 2\n");
    setup.linux.record(&kept, PluginState::Installed);
    setup.linux.records.lock().unwrap().push(InstalledPlugin {
        id: broken.id,
        name: broken.name.clone(),
        sha256: broken.sha256.clone(),
        state: PluginState::Failed,
        exit_code: Some(1),
        output: "no systemd\n".into(),
    });
    let job = Job {
        may_remove: false,
        ..setup.job(vec![wanted])
    };
    let shown = Mutex::new(Vec::new());
    let tell = |kind| {
        if let NewsKind::Rows(rows) = kind {
            shown.lock().unwrap().push(rows);
        }
    };
    let may_hold = adjust(&job, &setup.cache, &tell).await;
    assert_eq!(setup.linux.calls(), ["status", "install wanted"]);
    let last = shown.into_inner().unwrap().pop().unwrap();
    let states: Vec<(&str, ReceiverPluginState)> = last
        .iter()
        .map(|row| (row.name.as_str(), row.state))
        .collect();
    assert_eq!(
        states,
        [
            ("wanted", Installed),
            ("kept", Installed),
            ("broken", Failed)
        ]
    );
    assert_eq!(
        last[2].detail.as_deref(),
        Some("install.sh exited with 1: no systemd")
    );
    assert_eq!(may_hold, Some(true));

    // Nothing wanted either: Linux keeps all of it, and may still hold plugins.
    setup.linux.calls.lock().unwrap().clear();
    let job = Job {
        may_remove: false,
        ..setup.job(Vec::new())
    };
    let (may_hold, shown) = setup.adjust(&job).await;
    assert_eq!(setup.linux.calls(), ["status"]);
    assert_eq!(
        shown,
        [rows(&[
            ("kept", Installed),
            ("broken", Failed),
            ("wanted", Installed)
        ])]
    );
    assert_eq!(may_hold, Some(true));

    // The next whole list removes them.
    let (may_hold, _) = setup.adjust(&setup.job(Vec::new())).await;
    assert_eq!(
        setup.linux.calls(),
        [
            "status",
            "status",
            "remove kept",
            "remove broken",
            "remove wanted"
        ]
    );
    assert_eq!(may_hold, Some(false));
}

#[tokio::test]
async fn shows_why_an_install_failed_and_goes_on_with_the_next() {
    let setup = setup();
    let broken = setup.offer("broken", "exit 1\n");
    let fine = setup.offer("fine", "echo 2\n");
    setup.linux.failing.lock().unwrap().push("broken".into());
    let shown = Mutex::new(Vec::new());
    let tell = |kind| {
        if let NewsKind::Rows(rows) = kind {
            shown.lock().unwrap().push(rows);
        }
    };
    let job = setup.job(vec![broken, fine]);
    adjust(&job, &setup.cache, &tell).await;
    let last = shown.into_inner().unwrap().pop().unwrap();
    assert_eq!(
        last,
        [
            ReceiverPluginStatus {
                name: "broken".into(),
                state: Failed,
                detail: Some("install.sh exited with 1: Installing… systemctl: not found".into()),
            },
            ReceiverPluginStatus {
                name: "fine".into(),
                state: Installed,
                detail: None,
            },
        ]
    );
}

#[tokio::test]
async fn a_package_refused_by_linux_fails_alone() {
    let setup = setup();
    let refused = setup.offer("refused", "echo 1\n");
    let fine = setup.offer("fine", "echo 2\n");
    setup.linux.refusing.lock().unwrap().push("refused".into());
    let shown = Mutex::new(Vec::new());
    let tell = |kind| {
        if let NewsKind::Rows(rows) = kind {
            shown.lock().unwrap().push(rows);
        }
    };
    let job = setup.job(vec![refused, fine]);
    adjust(&job, &setup.cache, &tell).await;
    assert_eq!(
        setup.linux.calls(),
        ["status", "install refused", "install fine"]
    );
    let last = shown.into_inner().unwrap().pop().unwrap();
    assert_eq!(last[0].state, Failed);
    assert_eq!(
        last[0].detail.as_deref(),
        Some("receiver plugin install failed inside Linux: refused: install.sh is missing")
    );
    assert_eq!(last[1].state, Installed);
}

#[tokio::test]
async fn shows_a_package_that_could_not_be_had_as_failed() {
    let setup = setup();
    let missing = plugin(Uuid::new_v4(), "missing", &minimal("echo\n"), &[]);
    let not_a_zip = {
        let id = Uuid::new_v4();
        setup
            .packages
            .zips
            .lock()
            .unwrap()
            .push((id, b"junk".to_vec()));
        plugin(id, "junk", b"junk", &[])
    };
    let shown = Mutex::new(Vec::new());
    let tell = |kind| {
        if let NewsKind::Rows(rows) = kind {
            shown.lock().unwrap().push(rows);
        }
    };
    let job = setup.job(vec![missing, not_a_zip]);
    let may_hold = adjust(&job, &setup.cache, &tell).await;
    assert_eq!(setup.linux.calls(), ["status"], "nothing is sent to Linux");
    let last = shown.into_inner().unwrap().pop().unwrap();
    assert_eq!(last[0].state, Failed);
    assert!(
        last[0]
            .detail
            .as_deref()
            .unwrap()
            .starts_with("the package could not be downloaded")
    );
    assert_eq!(
        last[1].detail.as_deref(),
        Some("the package breaks a rule: the package is not a readable zip file")
    );
    assert_eq!(may_hold, Some(true));
}

#[tokio::test]
async fn shows_what_is_left_as_failed_when_linux_does_not_answer() {
    let setup = setup();
    let first = setup.offer("first", "echo 1\n");
    let second = setup.offer("second", "echo 2\n");
    let job = setup.job(vec![first, second]);
    setup.linux.records.lock().unwrap().clear();
    let shown = Mutex::new(Vec::new());
    let unreachable = Arc::clone(&setup.linux);
    let tell = |kind| {
        if let NewsKind::Rows(rows) = kind {
            shown.lock().unwrap().push(rows);
            // Linux goes quiet after the first look.
            unreachable.is_unreachable.store(true, Ordering::SeqCst);
        }
    };
    let may_hold = adjust(&job, &setup.cache, &tell).await;
    assert_eq!(setup.linux.calls(), ["status", "install first"]);
    let last = shown.into_inner().unwrap().pop().unwrap();
    assert!(last.iter().all(|row| row.state == Failed));
    assert_eq!(
        last[1].detail.as_deref(),
        Some("The sandbox did not answer: no answer")
    );
    assert_eq!(may_hold, Some(true));
}

#[tokio::test]
async fn stops_quietly_when_linux_stops_or_the_job_is_called_off() {
    let setup = setup();
    let plugin = setup.offer("first", "echo 1\n");
    setup.linux.is_stopped.store(true, Ordering::SeqCst);
    let (may_hold, shown) = setup.adjust(&setup.job(vec![plugin.clone()])).await;
    assert_eq!((may_hold, shown.len()), (None, 0));

    setup.linux.is_stopped.store(false, Ordering::SeqCst);
    setup.linux.calls.lock().unwrap().clear();
    let job = setup.job(vec![plugin]);
    job.stop.cancel();
    let (may_hold, _) = setup.adjust(&job).await;
    assert_eq!(may_hold, None);
    assert!(setup.linux.calls().is_empty());
}

#[tokio::test]
async fn runs_jobs_in_order_and_reports_each_end() {
    let setup = setup();
    let plugin = setup.offer("first", "echo 1\n");
    let (work, jobs) = mpsc::unbounded_channel();
    let (news, mut heard) = mpsc::unbounded_channel();
    let first = setup.job(vec![plugin]);
    let second = Job {
        generation: 2,
        ..setup.job(Vec::new())
    };
    work.send(Work::Adjust(first)).unwrap();
    work.send(Work::Prune(HashSet::new())).unwrap();
    work.send(Work::Adjust(second)).unwrap();
    drop(work);
    run(jobs, setup.cache, news).await;
    let mut ends = Vec::new();
    while let Ok(news) = heard.try_recv() {
        if let NewsKind::Finished { may_hold } = news.kind {
            ends.push((news.generation, may_hold));
        }
    }
    assert_eq!(ends, [(1, Some(true)), (2, Some(false))]);
    assert_eq!(
        setup.linux.calls(),
        ["status", "install first", "status", "remove first"]
    );
}
