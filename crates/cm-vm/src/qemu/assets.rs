//! Packager-supplied hashes, never discovered from an untrusted manifest beside QEMU.
use crate::VmError;
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PinnedFile {
    pub path: PathBuf,
    pub sha256: [u8; 32],
}
impl PinnedFile {
    pub fn verify(&self) -> Result<File, VmError> {
        if !self.path.is_absolute() {
            return Err(VmError::InvalidSpec(
                "pinned QEMU paths must be absolute".into(),
            ));
        }
        let metadata = std::fs::symlink_metadata(&self.path)
            .map_err(VmError::io("inspecting pinned QEMU asset"))?;
        if !metadata.is_file() || metadata.len() > 512 << 20 {
            return Err(VmError::InvalidSpec(
                "QEMU asset is not a bounded regular file".into(),
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Prevent mutation/deletion of a verified input until the VM exits.
            options
                .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
                .custom_flags(
                    windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
                );
        }
        let mut file = options
            .open(&self.path)
            .map_err(VmError::io("opening pinned QEMU asset"))?;
        #[cfg(windows)]
        super::windows::verify_regular(&file).map_err(VmError::io("checking QEMU asset handle"))?;
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        let mut length = 0u64;
        loop {
            let count = file
                .read(&mut buffer)
                .map_err(VmError::io("hashing pinned QEMU asset"))?;
            if count == 0 {
                break;
            }
            length += count as u64;
            if length > 512 << 20 {
                return Err(VmError::InvalidSpec("QEMU asset grew beyond limit".into()));
            }
            hash.update(&buffer[..count]);
        }
        if <[u8; 32]>::from(hash.finalize()) != self.sha256 {
            return Err(VmError::InvalidSpec("QEMU asset hash mismatch".into()));
        }
        Ok(file)
    }
}

#[derive(Debug, Clone)]
pub struct QemuAssets {
    pub executable: PinnedFile,
    pub firmware_code: PinnedFile,
    pub variables_template: PinnedFile,
}
impl QemuAssets {
    pub fn verify(&self) -> Result<Vec<File>, VmError> {
        Ok(vec![
            self.executable.verify()?,
            self.firmware_code.verify()?,
            self.variables_template.verify()?,
        ])
    }

    /// Existing UEFI state is retained; incomplete first writes are refused.
    pub fn prepare_variables(&self, directory: &Path) -> Result<(PathBuf, File), VmError> {
        use std::io::{Seek, SeekFrom};
        let mut template = self.variables_template.verify()?;
        let length = template
            .metadata()
            .map_err(VmError::io("inspecting UEFI template"))?
            .len();
        if !(64 * 1024..=16 * 1024 * 1024).contains(&length) {
            return Err(VmError::InvalidSpec(
                "invalid UEFI variable template size".into(),
            ));
        }
        let target = directory.join("uefi-vars.fd");
        match std::fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.is_file() && metadata.len() == length => {
                let hold = open_variables(&target, length)?;
                return Ok((target, hold));
            }
            Ok(_) => {
                return Err(VmError::InvalidSpec(
                    "invalid persistent UEFI variables; left untouched".into(),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(VmError::io("checking UEFI state")(error)),
        }
        let temporary = directory.join("uefi-vars.fd.new");
        let mut output =
            File::create_new(&temporary).map_err(VmError::io("creating UEFI variables"))?;
        template
            .seek(SeekFrom::Start(0))
            .map_err(VmError::io("reading UEFI template"))?;
        io::copy(&mut template, &mut output)
            .and_then(|_| output.flush())
            .and_then(|()| output.sync_all())
            .map_err(VmError::io("writing UEFI variables"))?;
        drop(output);
        install_new(&temporary, &target).map_err(VmError::io("installing UEFI variables"))?;
        let hold = open_variables(&target, length)?;
        Ok((target, hold))
    }
}

fn open_variables(path: &Path, length: u64) -> Result<File, VmError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        // QEMU may modify NVRAM; neither it nor another process may rename this handle.
        options
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options
        .open(path)
        .map_err(VmError::io("holding UEFI variables"))?;
    #[cfg(windows)]
    super::windows::verify_regular(&file).map_err(VmError::io("checking UEFI state handle"))?;
    let metadata = file
        .metadata()
        .map_err(VmError::io("inspecting UEFI state handle"))?;
    if !metadata.is_file() || metadata.len() != length {
        return Err(VmError::InvalidSpec(
            "UEFI state changed while opening; left untouched".into(),
        ));
    }
    Ok(file)
}

#[cfg(windows)]
fn install_new(source: &Path, target: &Path) -> io::Result<()> {
    super::windows::rename_new(source, target)
}

#[cfg(unix)]
fn install_new(source: &Path, target: &Path) -> io::Result<()> {
    std::fs::hard_link(source, target)?;
    std::fs::remove_file(source)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // Test fixture construction must fail immediately on invalid inputs.
mod tests {
    use super::*;
    fn pin(path: PathBuf) -> PinnedFile {
        let digest: [u8; 32] = Sha256::digest(std::fs::read(&path).unwrap()).into();
        PinnedFile {
            path,
            sha256: digest,
        }
    }
    #[test]
    fn initial_install_never_replaces_an_existing_state_file() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("new");
        let target = directory.path().join("existing");
        std::fs::write(&source, b"new variables").unwrap();
        std::fs::write(&target, b"original variables").unwrap();
        assert!(install_new(&source, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original variables");
        assert_eq!(std::fs::read(&source).unwrap(), b"new variables");
    }

    #[test]
    fn rejects_changed_assets_and_preserves_existing_uefi_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("firmware");
        std::fs::write(&path, vec![0u8; 128 * 1024]).unwrap();
        let pinned = pin(path.clone());
        let assets = QemuAssets {
            executable: pinned.clone(),
            firmware_code: pinned.clone(),
            variables_template: pinned.clone(),
        };
        let (state, hold) = assets.prepare_variables(dir.path()).unwrap();
        drop(hold);
        let mut bytes = std::fs::read(&state).unwrap();
        bytes[0] = 42;
        std::fs::write(&state, &bytes).unwrap();
        assert_eq!(assets.prepare_variables(dir.path()).unwrap().0, state);
        assert_eq!(std::fs::read(&state).unwrap()[0], 42);
        std::fs::write(path, b"replacement").unwrap();
        assert!(pinned.verify().is_err());
        std::fs::write(&state, b"truncated").unwrap();
        assert!(assets.prepare_variables(dir.path()).is_err());
        assert_eq!(std::fs::read(state).unwrap(), b"truncated");
    }
}
