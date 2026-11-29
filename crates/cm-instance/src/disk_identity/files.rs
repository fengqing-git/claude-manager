use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cm_vm::seed::{GuestBridge, GuestNetwork, GuestUser, SeedConfig, SeedKeys};
use cm_vm::{MacAddress, NicSpec, ShareKey, ShareSet, SharedDir, VmSpec, disk};
use uuid::Uuid;

use crate::archive_export::cleanup::Worker;
use crate::error::{InstanceError, Result};
use crate::store::InstanceDir;

pub(super) struct Inputs {
    pub base_image: PathBuf,
    pub instances: PathBuf,
    pub new_vm_directory: PathBuf,
    pub user: GuestUser,
    pub bridge: Option<GuestBridge>,
}

pub(super) struct Target {
    file: File,
    identity: (u64, u64),
    size: u64,
}

impl Target {
    pub(super) fn verify(&self, directory: &Path) -> Result<()> {
        canonical_directory(directory)?;
        check_new_account(directory)?;
        let current = open(&directory.join("disk.img"), true)?;
        let unchanged = (|| -> io::Result<bool> {
            Ok(cm_platform::file_identity(&self.file)? == self.identity
                && cm_platform::file_identity(&current)? == self.identity
                && self.file.metadata()?.len() == self.size
                && current.metadata()?.len() == self.size)
        })()
        .map_err(InstanceError::io("checking the initialized disk identity"))?;
        if !unchanged {
            return Err(super::failed(
                "the initialized disk was replaced or resized",
            ));
        }
        self.file
            .sync_all()
            .map_err(InstanceError::io("flushing the initialized disk"))
    }
}

pub(super) struct Plan {
    pub target: Target,
    pub base: Base,
    pub user: GuestUser,
    pub auth: cm_guest::GuestAuth,
    pub spec: VmSpec,
    pub worker: Worker,
}

pub(super) struct Base {
    path: PathBuf,
    file: File,
    identity: (u64, u64),
    size: u64,
    modified: SystemTime,
}

impl Base {
    pub(super) fn verify(&self) -> Result<()> {
        let current = open(&self.path, false)?;
        let unchanged = (|| -> io::Result<bool> {
            Ok(cm_platform::file_identity(&current)? == self.identity
                && cm_platform::file_identity(&self.file)? == self.identity
                && self.file.metadata()?.len() == self.size
                && self.file.metadata()?.modified()? == self.modified)
        })()
        .map_err(InstanceError::io("verifying the initializer base image"))?;
        if !unchanged {
            return Err(super::failed("the initializer base image changed"));
        }
        Ok(())
    }
}

pub(super) fn prepare(inputs: Inputs) -> Result<Plan> {
    let instances = canonical_directory(&inputs.instances)?;
    let target_directory = canonical_directory(&inputs.new_vm_directory)?;
    check_new_account(&target_directory)?;
    if target_directory.parent().and_then(Path::parent) != Some(instances.as_path()) {
        return Err(super::failed("the new disk is outside the instance store"));
    }
    let file = open(&target_directory.join("disk.img"), true)?;
    let size = file
        .metadata()
        .map_err(InstanceError::io("checking the new disk size"))?
        .len();
    let maximum = u64::from(cm_model::Resources::DISK_GIB.1) << 30;
    if !(4 << 20..=maximum).contains(&size) || !size.is_multiple_of(512) {
        return Err(super::failed("invalid new disk size"));
    }
    let target = Target {
        identity: cm_platform::file_identity(&file)
            .map_err(InstanceError::io("recording the new disk identity"))?,
        file,
        size,
    };
    let id = Uuid::new_v4();
    #[cfg(unix)]
    let temporary = tempfile::Builder::new()
        .prefix(&id.to_string())
        .rand_bytes(0)
        .tempdir_in(&instances)
        .map_err(InstanceError::io("creating the private disk initializer"))?;
    #[cfg(unix)]
    let worker = Worker::new(temporary)?;
    #[cfg(windows)]
    let worker = Worker::create_private(&instances.join(id.to_string()))?;
    let directory = InstanceDir::new(&instances, id);
    directory.create_private_dirs()?;
    let base_file = open(&inputs.base_image, false)?;
    let base = (|| -> io::Result<Base> {
        Ok(Base {
            identity: cm_platform::file_identity(&base_file)?,
            size: base_file.metadata()?.len(),
            modified: base_file.metadata()?.modified()?,
            path: inputs.base_image.clone(),
            file: base_file,
        })
    })()
    .map_err(InstanceError::io("checking the initializer base image"))?;
    if base.identity == target.identity {
        return Err(super::failed("the initializer base is the new disk"));
    }
    disk::create_instance_disk(
        &inputs.base_image,
        &directory.disk(),
        base.size.max(8 << 30),
    )?;
    let keys = cm_guest::keys::create_instance_keys(&directory.keys())?;
    let seed = SeedConfig {
        instance_id: id,
        hostname: "disk-initializer".into(),
        user: inputs.user.clone(),
        mac: MacAddress::for_instance(&id.to_string()),
        network: GuestNetwork::default(),
        keys: SeedKeys {
            authorized_key: keys.client_public,
            host_private_key: keys.host_private,
            host_public_key: keys.host_public,
        },
        timezone: "Etc/UTC".into(),
    };
    cm_vm::seed::write_seed_with_bridge(&seed, &directory.seed(), inputs.bridge.as_ref())?;
    let auth = cm_guest::keys::load_guest_auth(&directory.keys(), &inputs.user.name)?;
    let mut shares = ShareSet::default();
    shares.0.insert(
        ShareKey::new("disk-identity").map_err(|_| super::failed("invalid initializer share"))?,
        SharedDir {
            host_path: target_directory,
            read_only: false,
            conversations: None,
        },
    );
    let spec = VmSpec {
        id: id.to_string(),
        cpus: 2,
        memory_mib: 2048,
        root_disk: directory.disk(),
        seed_disk: directory.seed(),
        nics: vec![NicSpec {
            mac: seed.mac,
            mtu: NicSpec::DEFAULT_MTU,
        }],
        shares,
        state_dir: directory.vm(),
        guest_owner: cm_vm::GuestOwner {
            uid: inputs.user.uid,
            gid: inputs.user.gid,
        },
        hardware: None,
        hidden: Vec::new(),
        seed_identity: None,
    };
    Ok(Plan {
        target,
        base,
        user: inputs.user,
        auth,
        spec,
        worker,
    })
}

fn canonical_directory(path: &Path) -> Result<PathBuf> {
    cm_platform::check_owned_directory(path)
        .map_err(InstanceError::io("checking the disk initializer directory"))?;
    let canonical = path.canonicalize().map_err(InstanceError::io(
        "resolving the disk initializer directory",
    ))?;
    #[cfg(windows)]
    let same = cm_platform::without_verbatim_prefix(&canonical)
        == cm_platform::without_verbatim_prefix(path);
    #[cfg(not(windows))]
    let same = canonical == path;
    if !same {
        return Err(super::failed("initializer directories must be canonical"));
    }
    Ok(canonical)
}

fn check_new_account(directory: &Path) -> Result<()> {
    if directory.file_name().is_none_or(|name| name != "vm") {
        return Err(super::failed("invalid new VM directory"));
    }
    let account = directory
        .parent()
        .ok_or_else(|| super::failed("invalid new account directory"))?;
    canonical_directory(account)?;
    match std::fs::symlink_metadata(account.join("instance.json")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(InstanceError::io("checking the new account record")(error)),
        Ok(_) => return Err(super::failed("existing disks cannot be reinitialized")),
    }
    let marker = open(&account.join(".creating"), false)?;
    if marker
        .metadata()
        .map_err(InstanceError::io("checking the creation marker"))?
        .len()
        != 0
    {
        return Err(super::failed("invalid creation marker"));
    }
    Ok(())
}

fn open(path: &Path, writable: bool) -> Result<File> {
    open_inner(path, writable).map_err(InstanceError::io("opening a new disk safely"))
}

fn open_inner(path: &Path, writable: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(writable);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000).share_mode(3);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() || cm_platform::file_link_count(&file)? != 1 {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    cm_platform::check_owned_file(&file)?;
    Ok(file)
}

#[cfg(test)]
#[path = "files/size_tests.rs"]
mod size_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn private_account() -> (tempfile::TempDir, PathBuf) {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("account");
        cm_platform::create_private_dir(&root).unwrap();
        (scratch, root.canonicalize().unwrap())
    }

    #[test]
    fn refuses_committed_accounts_and_linked_creation_markers() {
        let (_scratch, root) = private_account();
        let directory = root.join("vm");
        cm_platform::create_private_dir(&directory).unwrap();
        assert!(check_new_account(&directory).is_err());
        std::fs::write(root.join(".creating"), b"").unwrap();
        assert!(check_new_account(&directory).is_ok());
        std::fs::write(root.join("instance.json"), b"{}").unwrap();
        assert!(check_new_account(&directory).is_err());
        std::fs::remove_file(root.join("instance.json")).unwrap();
        std::fs::rename(root.join(".creating"), root.join("marker")).unwrap();
        std::fs::hard_link(root.join("marker"), root.join(".creating")).unwrap();
        assert!(check_new_account(&directory).is_err());
        #[cfg(unix)]
        {
            std::fs::remove_file(root.join(".creating")).unwrap();
            std::os::unix::fs::symlink("marker", root.join(".creating")).unwrap();
            assert!(check_new_account(&directory).is_err());
        }
    }

    #[test]
    fn refuses_disk_replacement_resize_and_links() {
        let (_scratch, root) = private_account();
        std::fs::write(root.join(".creating"), b"").unwrap();
        let directory = root.join("vm");
        cm_platform::create_private_dir(&directory).unwrap();
        let path = directory.join("disk.img");
        let file = disk::create_sparse_disk(&path, 4 << 20).unwrap();
        let target = Target {
            identity: cm_platform::file_identity(&file).unwrap(),
            size: 4 << 20,
            file,
        };
        assert!(target.verify(&directory).is_ok());
        target.file.set_len(8 << 20).unwrap();
        assert!(target.verify(&directory).is_err());
        target.file.set_len(4 << 20).unwrap();
        std::fs::rename(&path, directory.join("original")).unwrap();
        disk::create_sparse_disk(&path, 4 << 20).unwrap();
        assert!(target.verify(&directory).is_err());
        std::fs::remove_file(&path).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("original", &path).unwrap();
            assert!(target.verify(&directory).is_err());
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::hard_link(directory.join("original"), &path).unwrap();
        assert!(target.verify(&directory).is_err());
    }

    #[test]
    fn refuses_a_foreign_store_or_a_base_aliased_to_the_target() {
        let (_scratch, root) = private_account();
        let instances = root.join("instances");
        let account = instances.join(Uuid::new_v4().to_string());
        let directory = account.join("vm");
        cm_platform::create_private_dir(&directory).unwrap();
        std::fs::write(account.join(".creating"), b"").unwrap();
        let disk = directory.join("disk.img");
        disk::create_sparse_disk(&disk, 4 << 20).unwrap();
        let other = root.join("other-instances");
        cm_platform::create_private_dir(&other).unwrap();
        for store in [&other, &instances] {
            let result = prepare(Inputs {
                base_image: disk.clone(),
                instances: store.clone(),
                new_vm_directory: directory.clone(),
                user: GuestUser::from_host("fixture", 1000, 1000, Path::new("/home/fixture"))
                    .unwrap(),
                bridge: None,
            });
            assert!(matches!(result, Err(InstanceError::GuestCommand { .. })));
            assert_eq!(std::fs::metadata(&disk).unwrap().len(), 4 << 20);
            assert_eq!(std::fs::read_dir(&instances).unwrap().count(), 1);
            assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
        }
    }
}
