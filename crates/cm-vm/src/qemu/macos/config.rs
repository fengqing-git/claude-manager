//! Turns a [`VmSpec`] into the helper's `configure` request, validating it on the way.

use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use cm_vmhelper::protocol::{ConfigureRequest, PROTOCOL_VERSION};

use super::MacAssets;
use super::folder_looks::FolderLooks;
use super::share_config::share_configs;
use crate::error::VmError;
use crate::sparse;
use crate::spec::{ShareSet, VmSpec};

pub(crate) const SHARE_TAG: &str = "cm";
pub(crate) const SHARE_ROOT: &str = "/mnt/cm";
const MTU: u16 = 1500;
const MAX_ID_LEN: usize = 64;
const MAX_LOG_BYTES: u64 = 8 << 20;
const MIN_VARIABLES_BYTES: u64 = 64 * 1024;
const MAX_VARIABLES_BYTES: u64 = 128 << 20;

/// Files of one VM in the instance's state directory.
#[derive(Debug, Clone)]
pub(crate) struct VmFiles {
    pub state_dir: PathBuf,
    pub uefi_vars: PathBuf,
    pub lock: PathBuf,
    pub console_log: PathBuf,
    pub helper_log: PathBuf,
}

impl VmFiles {
    pub(crate) fn new(state_dir: &Path) -> Self {
        Self {
            state_dir: state_dir.to_owned(),
            uefi_vars: state_dir.join("uefi-vars.fd"),
            lock: state_dir.join("vm.lock"),
            console_log: state_dir.join("console.log"),
            helper_log: state_dir.join("helper.log"),
        }
    }

    /// Creates the private state directory and keeps the helper's log from growing without
    /// bound. Blocking.
    pub(crate) fn prepare(&self) -> Result<(), VmError> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.state_dir)
            .map_err(VmError::io("creating the VM state directory"))?;
        rotate_if_large(&self.helper_log)
    }

    /// Existing firmware variables are kept; a file of another size is left untouched and
    /// refused. Blocking.
    pub(crate) fn prepare_variables(&self, template: &Path) -> Result<(), VmError> {
        let expected = std::fs::metadata(template)
            .map_err(VmError::io("inspecting the UEFI template"))?
            .len();
        if !(MIN_VARIABLES_BYTES..=MAX_VARIABLES_BYTES).contains(&expected) {
            return Err(VmError::InvalidSpec(
                "invalid UEFI variable template size".into(),
            ));
        }
        match std::fs::symlink_metadata(&self.uefi_vars) {
            Ok(found) if found.is_file() && found.len() == expected => return Ok(()),
            Ok(_) => {
                return Err(VmError::InvalidSpec(
                    "invalid UEFI variables; left untouched".into(),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(VmError::io("checking the UEFI variables")(error)),
        }
        let mut partial = self.uefi_vars.as_os_str().to_owned();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        let _ = std::fs::remove_file(&partial);
        let result = copy_private(template, &partial, expected)
            .and_then(|()| std::fs::rename(&partial, &self.uefi_vars));
        if result.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        result.map_err(VmError::io("writing the UEFI variables"))
    }
}

/// Almost all of the template is zeros, so the copy stays sparse.
fn copy_private(template: &Path, destination: &Path, length: u64) -> io::Result<()> {
    let mut input = std::fs::File::open(template)?;
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(destination)?;
    let mut writer = sparse::SparseWriter::new(output, length)?;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let count = sparse::read_block(&mut input, &mut buffer)?;
        if count == 0 {
            break;
        }
        writer.write_block(&buffer[..count])?;
    }
    writer.finish()?.sync_all()
}

fn rotate_if_large(path: &Path) -> Result<(), VmError> {
    let size = match std::fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(VmError::io("inspecting a VM log")(error)),
    };
    if size > MAX_LOG_BYTES {
        let mut rotated = path.as_os_str().to_owned();
        rotated.push(".1");
        std::fs::rename(path, rotated).map_err(VmError::io("rotating a VM log"))?;
    }
    Ok(())
}

pub(crate) async fn configure_request(
    spec: &VmSpec,
    files: &VmFiles,
    assets: &MacAssets,
    looks: &FolderLooks,
) -> Result<ConfigureRequest, VmError> {
    let id_is_valid = !spec.id.is_empty()
        && spec.id.len() <= MAX_ID_LEN
        && spec
            .id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if !id_is_valid {
        return Err(VmError::InvalidSpec(format!("instance id {:?}", spec.id)));
    }
    if spec.cpus == 0 || spec.memory_mib == 0 {
        return Err(VmError::InvalidSpec(
            "cpus and memory must be positive".into(),
        ));
    }
    let [nic] = spec.nics.as_slice() else {
        return Err(VmError::Unsupported(
            "anything but exactly one network interface",
        ));
    };
    if nic.mtu != MTU {
        return Err(VmError::InvalidSpec(format!(
            "MTU {} is not {MTU}",
            nic.mtu
        )));
    }
    Ok(ConfigureRequest {
        protocol: PROTOCOL_VERSION,
        instance_id: spec.id.clone(),
        cpus: spec.cpus,
        memory_mib: spec.memory_mib,
        mac: nic.mac.to_string(),
        qemu: absolute_utf8(&assets.qemu)?,
        firmware: absolute_utf8(&assets.firmware)?,
        root_disk: absolute_utf8(&spec.root_disk)?,
        seed_disk: absolute_utf8(&spec.seed_disk)?,
        uefi_vars: absolute_utf8(&files.uefi_vars)?,
        console_log: absolute_utf8(&files.console_log)?,
        lock_path: absolute_utf8(&files.lock)?,
        owner_uid: spec.guest_owner.uid,
        owner_gid: spec.guest_owner.gid,
        shares: share_configs(&spec.shares, &ShareSet::default(), looks).await?,
        smbios: match &spec.hardware {
            Some(profile) => crate::qemu::smbios::values(profile)?,
            None => Vec::new(),
        },
        disk_serial: spec
            .hardware
            .as_ref()
            .and_then(|profile| profile.disks.first())
            .map(|disk| disk.serial.chars().take(20).collect()),
        presentation: spec
            .hardware
            .as_ref()
            .and_then(|profile| profile.presentation.clone()),
        disk_identity: spec
            .hardware
            .as_ref()
            .and_then(crate::qemu::devices::disk_identity),
        hidden: spec
            .hidden
            .iter()
            .map(|path| absolute_utf8(path))
            .collect::<Result<_, _>>()?,
    })
}

pub(super) fn absolute_utf8(path: &Path) -> Result<String, VmError> {
    match path.to_str() {
        Some(text) if path.is_absolute() => Ok(text.to_owned()),
        _ => Err(VmError::InvalidSpec(format!(
            "{} must be an absolute UTF-8 path",
            path.display()
        ))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use super::super::folder_looks::tests::FakeDisk;
    use super::*;
    use crate::spec::{GuestOwner, MacAddress, NicSpec, ShareKey, SharedDir};

    fn assets() -> MacAssets {
        MacAssets {
            helper: "/app/cm-vmhelper".into(),
            qemu: "/app/cm-sandbox".into(),
            firmware: "/app/code.fd".into(),
            variables_template: "/app/vars.fd".into(),
            guest_bridge: "/app/cm-guest-bridge".into(),
        }
    }

    pub(crate) fn spec(state_dir: &Path, shares: ShareSet) -> VmSpec {
        VmSpec {
            id: "7d939e43-15f4-4f7d-84a3-53f180ca9f15".into(),
            cpus: 2,
            memory_mib: 2048,
            root_disk: state_dir.join("disk.img"),
            seed_disk: state_dir.join("seed.img"),
            nics: vec![NicSpec {
                mac: MacAddress::for_instance("x"),
                mtu: NicSpec::DEFAULT_MTU,
            }],
            shares,
            state_dir: state_dir.to_owned(),
            guest_owner: GuestOwner { uid: 501, gid: 20 },
            hardware: None,
            hidden: Vec::new(),
            seed_identity: None,
        }
    }

    async fn request(spec: &VmSpec) -> Result<ConfigureRequest, VmError> {
        let files = VmFiles::new(&spec.state_dir);
        configure_request(spec, &files, &assets(), &FolderLooks::default()).await
    }

    #[tokio::test]
    async fn the_request_carries_absolute_paths_and_the_owner() {
        let directory = tempfile::tempdir().unwrap();
        let spec = spec(directory.path(), ShareSet::default());
        let request = request(&spec).await.unwrap();
        assert_eq!(request.protocol, PROTOCOL_VERSION);
        assert_eq!(request.owner_uid, 501);
        assert_eq!(request.owner_gid, 20);
        assert!(request.uefi_vars.ends_with("uefi-vars.fd"));
    }

    #[tokio::test]
    async fn the_request_carries_the_hidden_folders() {
        let directory = tempfile::tempdir().unwrap();
        let mut spec = spec(directory.path(), ShareSet::default());
        spec.hidden = vec!["/Users/a/Library/Application Support/app".into()];
        let hidden = request(&spec).await.unwrap().hidden;
        assert_eq!(hidden, ["/Users/a/Library/Application Support/app"]);
        spec.hidden = vec!["relative".into()];
        assert!(request(&spec).await.is_err());
    }

    #[tokio::test]
    async fn a_shared_folder_that_does_not_answer_fails_the_request() {
        let directory = tempfile::tempdir().unwrap();
        let mut spec = spec(directory.path(), ShareSet::default());
        let folder = SharedDir::folder("/silent".into(), false);
        spec.shares.0.insert(ShareKey::new("p-1").unwrap(), folder);
        let files = VmFiles::new(&spec.state_dir);
        let (_disk, looks) = FakeDisk::new(&["/silent"], Duration::from_millis(50));
        let refused = configure_request(&spec, &files, &assets(), &looks).await;
        assert!(matches!(
            refused,
            Err(VmError::Io { source, .. }) if source.kind() == io::ErrorKind::TimedOut
        ));
    }

    #[tokio::test]
    async fn the_request_carries_at_most_twenty_disk_serial_characters() {
        let directory = tempfile::tempdir().unwrap();
        let mut spec = spec(directory.path(), ShareSet::default());
        let mut hardware = cm_model::HardwareProfile::default();
        hardware.disks[0].serial = "0123456789ABCDEFGHIJKLMNOP".into();
        spec.hardware = Some(hardware);

        let request = request(&spec).await.unwrap();

        assert_eq!(request.disk_serial.as_deref(), Some("0123456789ABCDEFGHIJ"));
    }

    #[tokio::test]
    async fn a_new_profile_carries_its_persistent_presentation_and_nvme_identity() {
        let directory = tempfile::tempdir().unwrap();
        let mut spec = spec(directory.path(), ShareSet::default());
        let mut hardware = cm_model::HardwareProfile::generate_new(
            cm_model::HardwareArch::Aarch64,
            [0x61; 32],
            &[],
            2048,
        )
        .unwrap();
        hardware.disks[0].serial = "0123456789ABCDEFGHIJKLMNOP".into();
        hardware.disks[0].model = "X".repeat(40);
        hardware.disks[0].firmware = "F".repeat(8);
        spec.hardware = Some(hardware.clone());

        let request = request(&spec).await.unwrap();

        assert_eq!(request.presentation, hardware.presentation);
        assert_eq!(request.disk_serial.as_deref(), Some("0123456789ABCDEFGHIJ"));
        let identity = request.disk_identity.unwrap();
        assert_eq!(identity.serial, "0123456789ABCDEFGHIJ");
        assert_eq!(identity.model.len(), 40);
        assert_eq!(identity.firmware.len(), 8);
        assert_eq!(identity.wwn, hardware.disks[0].wwn);
    }

    #[tokio::test]
    async fn rejects_a_bad_id_mtu_and_nic_count() {
        let directory = tempfile::tempdir().unwrap();
        let mut bad = spec(directory.path(), ShareSet::default());
        bad.id = "a/b".into();
        assert!(request(&bad).await.is_err());
        let mut bad = spec(directory.path(), ShareSet::default());
        bad.nics[0].mtu = 9000;
        assert!(request(&bad).await.is_err());
        let mut bad = spec(directory.path(), ShareSet::default());
        bad.nics.clear();
        assert!(request(&bad).await.is_err());
    }

    #[test]
    fn firmware_variables_are_created_once_and_never_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let template = directory.path().join("template");
        std::fs::write(&template, vec![0u8; 128 * 1024]).unwrap();
        let state = directory.path().join("vm");
        let files = VmFiles::new(&state);
        files.prepare().unwrap();
        files.prepare_variables(&template).unwrap();
        let mut changed = std::fs::read(&files.uefi_vars).unwrap();
        changed[0] = 42;
        std::fs::write(&files.uefi_vars, &changed).unwrap();
        files.prepare_variables(&template).unwrap();
        assert_eq!(std::fs::read(&files.uefi_vars).unwrap()[0], 42);
        std::fs::write(&files.uefi_vars, b"truncated").unwrap();
        assert!(files.prepare_variables(&template).is_err());
        assert_eq!(std::fs::read(&files.uefi_vars).unwrap(), b"truncated");
    }
}
