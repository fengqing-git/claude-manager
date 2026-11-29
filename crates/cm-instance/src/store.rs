//! An account's files: `instances/<id>/{instance.json, vm/, keys/}`.
//!
//! `instance.json` is written last by `create`, so its presence means the
//! disk, keys and seed are complete. Everything here blocks.

#[cfg(unix)]
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use cm_vm::MacAddress;
use cm_vm::seed::GuestUser;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{InstanceError, Result};

const RECORD_FORMAT: u32 = 1;
const MAX_RECORD_BYTES: u64 = 64 * 1024;

#[cfg(unix)]
type RecordFile = File;
#[cfg(windows)]
type RecordFile = cm_platform::WindowsAtomicFile;

#[derive(Debug, Clone)]
pub(crate) struct InstanceDir {
    root: PathBuf,
}

impl InstanceDir {
    pub(crate) fn new(instances: &Path, id: Uuid) -> Self {
        Self {
            root: instances.join(id.to_string()),
        }
    }

    /// Disk, seed and the helper's state (EFI variables, logs, lock).
    pub(crate) fn vm(&self) -> PathBuf {
        self.root.join("vm")
    }

    pub(crate) fn keys(&self) -> PathBuf {
        self.root.join("keys")
    }

    pub(crate) fn disk(&self) -> PathBuf {
        self.vm().join("disk.img")
    }

    pub(crate) fn seed(&self) -> PathBuf {
        self.vm().join("seed.img")
    }

    pub(crate) fn uefi_variables(&self) -> PathBuf {
        self.vm().join("uefi-vars.fd")
    }

    pub(crate) fn record(&self) -> PathBuf {
        self.root.join("instance.json")
    }

    /// Present while `create` runs: proves a folder without a record is ours to discard.
    pub(crate) fn creating_marker(&self) -> PathBuf {
        self.root.join(".creating")
    }

    /// Everything `create` writes, the marker last so it is removed last.
    pub(crate) fn own_entries(&self) -> [PathBuf; 5] {
        [
            self.vm(),
            self.keys(),
            self.record().with_extension("json.tmp"),
            self.record(),
            self.creating_marker(),
        ]
    }

    pub(crate) fn create_private_dirs(&self) -> Result<()> {
        for directory in [self.root.clone(), self.vm()] {
            #[cfg(unix)]
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&directory)
                .map_err(InstanceError::io("creating the account directory"))?;
            #[cfg(windows)]
            cm_platform::create_private_dir(&directory).map_err(|error| {
                InstanceError::io("creating the account directory")(io::Error::other(error))
            })?;
        }
        Ok(())
    }
}

/// What must survive daemon restarts about an account's VM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct InstanceRecord {
    pub format: u32,
    /// Base image the disk was cloned from. New accounts use newer images;
    /// existing disks are never rebased.
    pub base_image: String,
    pub guest_user: UserRecord,
    /// cloud-init finished once; later boots do not wait for it.
    pub first_boot_done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_identity: Option<Uuid>,
    /// The address the seed wrote into the guest's network configuration. Accounts copied
    /// from another one keep it, so a copy never loses its network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_mac: Option<String>,
    /// The guest's host name. Accounts created before host names were chosen for the machine
    /// get one at their next boot; copies keep the name of the account they came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UserRecord {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
}

impl From<&GuestUser> for UserRecord {
    fn from(user: &GuestUser) -> Self {
        Self {
            name: user.name.clone(),
            uid: user.uid,
            gid: user.gid,
            home: user.home.clone(),
        }
    }
}

impl InstanceRecord {
    pub(crate) fn network_address(&self, account: Uuid) -> MacAddress {
        self.network_mac
            .as_deref()
            .and_then(MacAddress::parse)
            .unwrap_or_else(|| {
                MacAddress::for_instance(&self.network_identity.unwrap_or(account).to_string())
            })
    }

    pub(crate) fn new(
        base_image: String,
        user: &GuestUser,
        network_mac: String,
        hostname: String,
    ) -> Self {
        Self {
            format: RECORD_FORMAT,
            base_image,
            guest_user: user.into(),
            first_boot_done: false,
            network_identity: None,
            network_mac: Some(network_mac),
            hostname: Some(hostname),
        }
    }

    /// `None` when the account was never (completely) created.
    pub(crate) fn load(path: &Path) -> Result<Option<Self>> {
        let file = match cm_platform::open_without_links(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(InstanceError::io("opening the account record")(error)),
        };
        if cm_platform::file_link_count(&file)
            .map_err(InstanceError::io("checking the account record"))?
            != 1
        {
            return Err(InstanceError::Record("linked account record".into()));
        }
        let mut text = String::new();
        file.take(MAX_RECORD_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(InstanceError::io("reading the account record"))?;
        if text.len() as u64 > MAX_RECORD_BYTES {
            return Err(InstanceError::Record("too large".into()));
        }
        let record: Self = serde_json::from_str(&text).map_err(InstanceError::RecordFormat)?;
        if record.format != RECORD_FORMAT {
            return Err(InstanceError::Record(format!(
                "unsupported format {}",
                record.format
            )));
        }
        if record.network_identity.is_some_and(|id| id.is_nil()) {
            return Err(InstanceError::Record("invalid network identity".into()));
        }
        if record
            .network_mac
            .as_deref()
            .is_some_and(|mac| MacAddress::parse(mac).is_none())
        {
            return Err(InstanceError::Record("invalid network address".into()));
        }
        if record
            .hostname
            .as_deref()
            .is_some_and(|name| !cm_vm::seed::hostname::is_valid(name))
        {
            return Err(InstanceError::Record("invalid host name".into()));
        }
        Ok(Some(record))
    }

    /// Replaces the record atomically: a crash leaves either the old or the new one.
    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        self.save_with_replace(path, replace_record)
    }

    fn save_with_replace(
        &self,
        path: &Path,
        replace: impl FnOnce(RecordFile, &Path, &Path) -> io::Result<()>,
    ) -> Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(InstanceError::RecordFormat)?;
        let temporary = path.with_extension("json.tmp");
        #[cfg(unix)]
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        #[cfg(unix)]
        let mut file = options
            .open(&temporary)
            .map_err(InstanceError::io("writing the account record"))?;
        #[cfg(windows)]
        let mut file = RecordFile::open(&temporary, path)
            .map_err(InstanceError::io("writing the account record"))?;
        file.write_all(&json)
            .and_then(|()| file.sync_all())
            .map_err(InstanceError::io("writing the account record"))?;
        replace(file, &temporary, path).map_err(InstanceError::io("saving the account record"))
    }
}

#[cfg(unix)]
fn replace_record(_file: RecordFile, source: &Path, destination: &Path) -> io::Result<()> {
    std::fs::rename(source, destination)
}

#[cfg(windows)]
fn replace_record(file: RecordFile, _source: &Path, _destination: &Path) -> io::Result<()> {
    file.replace()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> GuestUser {
        GuestUser::from_host("zoe", 501, 20, Path::new("/Users/me")).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn record_round_trips_and_is_private() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("instance.json");
        assert_eq!(InstanceRecord::load(&path).unwrap(), None);
        let mut record = InstanceRecord::new(
            "20261001-2618".into(),
            &user(),
            "aa:bb:cc:00:00:01".into(),
            "test-laptop".into(),
        );
        record.save(&path).unwrap();
        record.first_boot_done = true;
        record.save(&path).unwrap();
        assert_eq!(InstanceRecord::load(&path).unwrap(), Some(record));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn rejects_unknown_formats_and_oversized_records() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("instance.json");
        let mut record = InstanceRecord::new(
            "v".into(),
            &user(),
            "aa:bb:cc:00:00:01".into(),
            "test-laptop".into(),
        );
        record.format = 2;
        record.save(&path).unwrap();
        assert!(InstanceRecord::load(&path).is_err());
        std::fs::write(&path, vec![b' '; MAX_RECORD_BYTES as usize + 10]).unwrap();
        assert!(InstanceRecord::load(&path).is_err());
    }

    #[test]
    fn failed_replacement_preserves_the_old_record_and_a_complete_temporary() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("instance.json");
        let mut record = InstanceRecord::new(
            "v".into(),
            &user(),
            "aa:bb:cc:00:00:01".into(),
            "test-laptop".into(),
        );
        record.save(&path).unwrap();
        let previous = std::fs::read(&path).unwrap();
        record.first_boot_done = true;
        assert!(
            record
                .save_with_replace(&path, |_file, source, destination| {
                    assert_eq!(destination, path);
                    assert_eq!(std::fs::read(destination).unwrap(), previous);
                    assert_eq!(
                        std::fs::read(source).unwrap(),
                        serde_json::to_vec_pretty(&record).unwrap()
                    );
                    Err(io::Error::from_raw_os_error(32))
                })
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), previous);
        let temporary = path.with_extension("json.tmp");
        assert_eq!(
            std::fs::read(&temporary).unwrap(),
            serde_json::to_vec_pretty(&record).unwrap()
        );
        record.save(&path).unwrap();
        assert_eq!(InstanceRecord::load(&path).unwrap(), Some(record));
        assert!(!temporary.exists());
    }

    #[test]
    fn layout_is_per_account() {
        let id = Uuid::nil();
        let dir = InstanceDir::new(Path::new("/data/instances"), id);
        assert_eq!(
            dir.disk(),
            Path::new("/data/instances/00000000-0000-0000-0000-000000000000/vm/disk.img")
        );
        assert!(dir.record().ends_with("instance.json"));
        assert!(dir.keys().ends_with("keys"));
    }
}
