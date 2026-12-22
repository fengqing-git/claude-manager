//! A stand-in for an external disk that holds accounts' Linux, which can be unplugged, and
//! daemons with accounts on it. They run on cm-instance's fake hypervisor.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_model::{InstanceId, Profile};
use cm_platform::{DiskFolderRules, prepare_disk_location};
use cm_proto::{ApiError, InstanceState, InstanceStatus, StartInstance, StopInstance, method};
use cm_store::DiskLocationRecord;
use tempfile::TempDir;

use super::canonical;
use super::real::{RealDaemon, exit_ip_service};

/// Stands in for an external disk with the folder for accounts' Linux on it, which the app made.
pub struct Disk {
    /// Holds the mounted disk, or it while it is away under another name.
    _computer: TempDir,
    pub mounted: PathBuf,
    away: PathBuf,
    pub location: DiskLocationRecord,
}

impl Disk {
    pub fn new() -> Self {
        let computer = TempDir::new().unwrap();
        let volumes = canonical(computer.path());
        let mounted = volumes.join("Disk");
        std::fs::create_dir(&mounted).unwrap();
        let rules = DiskFolderRules {
            profile: Profile::Dev,
            own: Vec::new(),
            shared: Vec::new(),
            needed_bytes: None,
        };
        let folder = prepare_disk_location(&mounted, &rules).unwrap();
        Self {
            _computer: computer,
            away: volumes.join("not connected"),
            mounted,
            location: DiskLocationRecord {
                id: folder.id.into(),
                path: folder.root.to_str().unwrap().to_owned(),
                created_at: jiff::Timestamp::now(),
            },
        }
    }

    /// The folder for accounts' Linux, one folder in it for each.
    pub fn folder(&self) -> &Path {
        Path::new(&self.location.path)
    }

    /// The account's own folder in it.
    pub fn account(&self, id: InstanceId) -> PathBuf {
        self.folder().join(id.to_string())
    }

    pub fn disconnect(&self) {
        std::fs::rename(&self.mounted, &self.away).unwrap();
    }

    pub fn connect(&self) {
        std::fs::rename(&self.away, &self.mounted).unwrap();
    }
}

/// A daemon with "Work", ready to start, whose disk is on `disk`.
pub async fn with_work_on(disk: &Disk) -> (RealDaemon, Client, InstanceId) {
    let (daemon, client, ids) = with_accounts_on(disk, &["Work"]).await;
    (daemon, client, ids[0])
}

/// A daemon with accounts named `names`, ready to start, whose disks are on `disk`; their ids in
/// the same order.
pub async fn with_accounts_on(
    disk: &Disk,
    names: &[&str],
) -> (RealDaemon, Client, Vec<InstanceId>) {
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    };
    let location = Some(disk.location.clone());
    let (daemon, accounts) = RealDaemon::start_with_disks_in(location, names, endpoints).await;
    let (client, ids) = daemon.made_ready(accounts).await;
    (daemon, client, ids)
}

/// Starts "Work".
pub async fn start(client: &Client) -> Result<InstanceStatus, ApiError> {
    start_account(client, "Work").await
}

pub async fn start_account(client: &Client, name: &str) -> Result<InstanceStatus, ApiError> {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: name.into(),
            wait: true,
        })
        .await
}

/// Stops "Work".
pub async fn stop(client: &Client) {
    stop_account(client, "Work").await;
}

pub async fn stop_account(client: &Client, name: &str) {
    let status = client
        .call::<method::InstanceStop>(StopInstance {
            instance: name.into(),
            force: false,
        })
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Stopped);
}

/// Every file and folder below `folder`.
pub fn tree(folder: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    let mut left = vec![folder.to_owned()];
    while let Some(folder) = left.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                left.push(entry.path());
            }
            found.insert(entry.path());
        }
    }
    found
}
