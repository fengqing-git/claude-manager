use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use tempfile::{Builder, TempDir};

pub(super) fn prepare(profile: &Path) -> io::Result<PathBuf> {
    private_directory(
        profile
            .parent()
            .ok_or_else(|| io::Error::other("invalid account profile"))?,
        false,
    )?;
    private_directory(profile, true)?;
    private_directory(&profile.join("tmp"), true)?;
    profile.canonicalize()
}

pub(super) fn singleton() -> io::Result<TempDir> {
    let name = format!("cm-browser-{}", InstanceId::generate().as_uuid().simple());
    let directory = Builder::new()
        .prefix(&name)
        .rand_bytes(0)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/private/tmp")?;
    private_directory(directory.path(), false)?;
    Ok(directory)
}

fn private_directory(path: &Path, create: bool) -> io::Result<()> {
    if create {
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir()
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.uid() != nix::unistd::geteuid().as_raw()
    {
        return Err(io::Error::other("browser directory is not private"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn singleton_directories_are_private_distinct_and_short() {
        let first = singleton().unwrap();
        let second = singleton().unwrap();
        assert_ne!(first.path(), second.path());
        assert!(first.path().join("SingletonSocket").as_os_str().len() < 104);
        for directory in [&first, &second] {
            let name = directory.path().file_name().unwrap().to_str().unwrap();
            let suffix = name.strip_prefix("cm-browser-").unwrap();
            assert_eq!(suffix.len(), 32);
            assert!(suffix.bytes().all(|value| value.is_ascii_hexdigit()));
            private_directory(directory.path(), false).unwrap();
        }
    }

    #[test]
    fn rejects_public_or_linked_profile_directories() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("account");
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(prepare(&target.join("browser")).is_err());
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
        let link = directory.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(prepare(&link.join("browser")).is_err());
    }
}
