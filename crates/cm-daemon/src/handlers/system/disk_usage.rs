//! `system.diskUsage`: what the app's data takes on disk, by category and by account.
//!
//! The clone sources (Linux base images) count every block they hold; everything else counts
//! only the blocks it shares with no other file, so an account's Linux disk, a clone of a base
//! image, counts what it changed. Measuring runs on a blocking
//! thread and stops after [`TIME_LIMIT`]; the answer is then partial.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_platform::{Count, DiskMeter};
use cm_proto::{AccountDiskUsage, ApiError, DiskUsage};

use crate::daemon::Daemon;
use crate::errors::api;

const TIME_LIMIT: Duration = Duration::from_secs(10);
/// How much longer the request waits for a measurement stuck in one slow file system call.
const GRACE: Duration = Duration::from_secs(5);

pub(crate) async fn disk_usage(daemon: &Daemon) -> Result<DiskUsage, ApiError> {
    let accounts: Vec<InstanceId> = daemon
        .store
        .call(|store| store.list_instances())
        .await?
        .into_iter()
        .map(|instance| instance.id)
        .collect();
    let layout = Layout {
        data: daemon.paths.data_dir().to_owned(),
        logs: daemon.paths.log_dir().to_owned(),
    };
    let so_far = Arc::new(Mutex::new(DiskUsage::default()));
    let measuring = tokio::task::spawn_blocking({
        let so_far = Arc::clone(&so_far);
        move || measure(&layout, &accounts, TIME_LIMIT, &so_far)
    });
    match tokio::time::timeout(TIME_LIMIT + GRACE, measuring).await {
        Ok(measured) => measured.map_err(api),
        // Stuck in one file system call: report what was measured before it.
        Err(_) => {
            tracing::warn!("measuring the disk usage did not finish in time");
            let mut partial = so_far
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            partial.is_partial = true;
            Ok(partial)
        }
    }
}

struct Layout {
    data: PathBuf,
    logs: PathBuf,
}

/// Blocking. `so_far` follows along, for an answer that can't wait for the end.
fn measure(
    layout: &Layout,
    accounts: &[InstanceId],
    limit: Duration,
    so_far: &Mutex<DiskUsage>,
) -> DiskUsage {
    let mut walk = Walk {
        meter: DiskMeter::new(limit),
        has_gaps: false,
        usage: DiskUsage {
            accounts: accounts
                .iter()
                .map(|id| AccountDiskUsage {
                    instance: *id,
                    linux: 0,
                })
                .collect(),
            ..DiskUsage::default()
        },
    };
    for (name, path) in walk.children(&layout.data) {
        if path == layout.logs {
            walk.usage.logs += walk.meter.measure(&path, Count::Private);
        } else {
            walk.top_level(&name, &path);
        }
        walk.publish(so_far);
    }
    if !layout.logs.starts_with(&layout.data) {
        walk.usage.logs += walk.meter.measure(&layout.logs, Count::Private);
    }
    walk.usage.is_partial = walk.has_gaps || !walk.meter.is_complete();
    walk.publish(so_far);
    walk.usage
}

struct Walk {
    meter: DiskMeter,
    /// A folder could not be listed.
    has_gaps: bool,
    usage: DiskUsage,
}

impl Walk {
    fn top_level(&mut self, name: &OsString, path: &Path) {
        match name.to_str() {
            Some("components") => {
                for (name, path) in self.children(path) {
                    match name.to_str() {
                        Some("linux") => {
                            self.usage.linux_images += self.meter.measure(&path, Count::Allocated);
                        }
                        _ => self.usage.other += self.meter.measure(&path, Count::Private),
                    }
                }
            }
            Some("downloads") => self.usage.downloads += self.meter.measure(path, Count::Private),
            Some("trash") => self.usage.trash += self.meter.measure(path, Count::Private),
            Some("conversations") => {
                self.usage.conversations += self.meter.measure(path, Count::Private);
            }
            Some("instances") => self.accounts(path),
            _ => self.usage.other += self.meter.measure(path, Count::Private),
        }
    }

    fn accounts(&mut self, instances: &Path) {
        for (name, path) in self.children(instances) {
            let index = name
                .to_str()
                .and_then(|name| name.parse::<InstanceId>().ok())
                .and_then(|id| {
                    self.usage
                        .accounts
                        .iter()
                        .position(|account| account.instance == id)
                });
            let Some(index) = index else {
                self.usage.other += self.meter.measure(&path, Count::Private);
                continue;
            };
            for (_, path) in self.children(&path) {
                self.usage.accounts[index].linux += self.meter.measure(&path, Count::Private);
            }
        }
    }

    /// What is in `folder`, by name. Nothing there is no gap; an unreadable folder is.
    fn children(&mut self, folder: &Path) -> Vec<(OsString, PathBuf)> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    self.has_gaps = true;
                }
                return Vec::new();
            }
        };
        let mut children = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => children.push((entry.file_name(), entry.path())),
                Err(_) => self.has_gaps = true,
            }
        }
        children.sort();
        children
    }

    fn publish(&self, so_far: &Mutex<DiskUsage>) {
        *so_far.lock().unwrap_or_else(PoisonError::into_inner) = self.usage.clone();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn file(path: &Path, mebibytes: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut chunk = vec![0_u8; MIB as usize];
        for _ in 0..mebibytes {
            for byte in &mut chunk {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *byte = state as u8;
            }
            file.write_all(&chunk).unwrap();
        }
        file.sync_all().unwrap();
    }

    /// A copy-on-write clone, as account disks are made; `false` where the volume can't.
    fn clone_file(from: &Path, to: &Path) -> bool {
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        let mut command = std::process::Command::new("/bin/cp");
        command.arg("-c").arg(from).arg(to);
        cm_platform::std_child_output(&mut command).is_ok_and(|output| output.status.success())
    }

    fn about(bytes: u64, mebibytes: u64) -> bool {
        (mebibytes * MIB..(mebibytes + 1) * MIB).contains(&bytes)
    }

    #[test]
    fn data_is_split_by_category_and_account() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let (one, two) = (InstanceId::generate(), InstanceId::generate());
        let base = data.join("components/linux/20261001/disk.raw");
        file(&base, 6);
        file(&data.join("downloads/linux.part"), 1);
        file(&data.join("trash/old/disk.img"), 1);
        file(&data.join("conversations/project/session.jsonl"), 1);
        file(&data.join("state.db"), 1);
        file(&data.join("logs/daemon.log"), 1);
        let disk = data.join(format!("instances/{one}/vm/disk.img"));
        let is_cloned = clone_file(&base, &disk);
        if !is_cloned {
            file(&disk, 6);
        }
        file(&data.join(format!("instances/{one}/keys/client")), 1);
        file(
            &data.join(format!("instances/{}/vm/disk.img", InstanceId::generate())),
            1,
        );
        let layout = Layout {
            logs: data.join("logs"),
            data,
        };
        let so_far = Mutex::new(DiskUsage::default());

        let usage = measure(&layout, &[two, one], Duration::from_secs(30), &so_far);
        assert!(!usage.is_partial);
        assert!(about(usage.linux_images, 6), "{usage:?}");
        assert!(about(usage.downloads, 1), "{usage:?}");
        assert!(about(usage.trash, 1), "{usage:?}");
        assert!(about(usage.conversations, 1), "{usage:?}");
        assert!(about(usage.logs, 1), "{usage:?}");
        // The settings database and a leftover account folder.
        assert!(about(usage.other, 2), "{usage:?}");
        let accounts: Vec<InstanceId> = usage.accounts.iter().map(|a| a.instance).collect();
        assert_eq!(accounts, [two, one], "accounts keep their order");
        assert_eq!(usage.accounts[0].linux, 0);
        // The cloned disk shares all of its blocks with the base image.
        let linux_mebibytes = if is_cloned { 1 } else { 7 };
        assert!(about(usage.accounts[1].linux, linux_mebibytes), "{usage:?}");
        assert_eq!(*so_far.lock().unwrap(), usage);
    }

    #[test]
    fn running_out_of_time_gives_a_partial_answer() {
        let root = tempfile::tempdir().unwrap();
        file(&root.path().join("data/state.db"), 1);
        let layout = Layout {
            data: root.path().join("data"),
            logs: root.path().join("logs"),
        };
        let usage = measure(&layout, &[], Duration::ZERO, &Mutex::default());
        assert!(usage.is_partial);
    }
}
