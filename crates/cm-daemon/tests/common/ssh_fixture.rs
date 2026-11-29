//! An account with everything a test of SSH access looks at: the settings in the temporary
//! home folder, the keys Linux was told to accept, and the stand-in `ssh`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cm_client::Client;
use cm_model::InstanceId;
use cm_proto::{InstanceState, StartInstance, StopInstance, method};

use super::real::RealDaemon;
use super::ssh::{ALIAS, MANAGED_FOLDER};

/// The first account of a daemon whose accounts run on the fake hypervisor, and the temporary
/// home folder its SSH settings go to.
pub struct Fixture {
    pub daemon: RealDaemon,
    pub client: Client,
    pub id: InstanceId,
}

impl Fixture {
    /// An account named `Work` whose Linux exists (it ran once) and is stopped again.
    pub async fn stopped() -> Self {
        let fixture = Self::running().await;
        fixture.stop().await;
        fixture
    }

    pub async fn running() -> Self {
        let fixture = Self::with_accounts(&["Work"]).await;
        fixture.start().await;
        fixture
    }

    /// Accounts that have never run; the first one is the fixture's own.
    pub async fn with_accounts(names: &[&str]) -> Self {
        let (daemon, client, ids) = RealDaemon::with_ready_accounts(names).await;
        Self {
            daemon,
            client,
            id: ids[0],
        }
    }

    pub async fn start(&self) {
        let status = self
            .client
            .call::<method::InstanceStart>(StartInstance {
                instance: "Work".into(),
                wait: true,
            })
            .await
            .unwrap();
        assert_eq!(status.state, InstanceState::Running);
    }

    pub async fn stop(&self) {
        self.client
            .call::<method::InstanceStop>(StopInstance {
                instance: "Work".into(),
                force: false,
            })
            .await
            .unwrap();
    }

    pub fn ssh_dir(&self) -> PathBuf {
        self.daemon.daemon.home().join(".ssh")
    }

    pub fn managed(&self, file: &str) -> PathBuf {
        self.ssh_dir().join(MANAGED_FOLDER).join(file)
    }

    pub fn user_config(&self) -> String {
        std::fs::read_to_string(self.ssh_dir().join("config")).unwrap()
    }

    /// The key data Linux was last told to accept; `None` until it was told anything.
    pub fn keys_in_linux(&self) -> Option<Vec<String>> {
        self.daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .local_ssh_keys
            .clone()
    }

    /// The key data of the public key in the managed folder.
    pub fn public_key_data(&self) -> String {
        let line = std::fs::read_to_string(self.managed(&format!("keys/{ALIAS}.pub"))).unwrap();
        line.split(' ').nth(1).unwrap().to_owned()
    }

    pub fn ssh_program(&self) -> PathBuf {
        super::ssh::program(self.daemon.daemon.dir.path())
    }
}

/// Starts the account and stops it again: its Linux is made by the first start.
pub async fn run_once(client: &Client, name: &str) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: name.into(),
            wait: true,
        })
        .await
        .unwrap();
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: name.into(),
            force: false,
        })
        .await
        .unwrap();
}

pub fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o7777
}

/// The names in `dir`, sorted.
pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
