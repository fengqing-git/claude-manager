use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::{fs, io};

use sha2::{Digest, Sha256};

use super::super::{Result, failed, whole_hash};
use super::config::ensure;

fn version_target(path: &Path, metadata: &fs::Metadata) -> Result<Vec<u8>> {
    ensure(
        metadata.uid() == nix::unistd::geteuid().as_raw()
            && metadata.nlink() == 1
            && metadata.len() <= 64,
        "profile_version_link_not_owned",
    )?;
    let target = fs::read_link(path).map_err(|_| failed("profile_version_link_read"))?;
    let value = target
        .to_str()
        .ok_or_else(|| failed("profile_version_link_invalid"))?;
    let (version, ipc) = value
        .split_once(':')
        .ok_or_else(|| failed("profile_version_link_invalid"))?;
    let parts = version.split('.').collect::<Vec<_>>();
    ensure(
        matches!(ipc, "0" | "1")
            && parts.len() == 4
            && parts[0] == "156"
            && parts.iter().all(|part| {
                !part.is_empty()
                    && part.bytes().all(|byte| byte.is_ascii_digit())
                    && part.parse::<u32>().is_ok()
            }),
        "profile_version_link_invalid",
    )?;
    let after = fs::symlink_metadata(path).map_err(|_| failed("profile_version_link_metadata"))?;
    ensure(
        after.file_type().is_symlink()
            && after.dev() == metadata.dev()
            && after.ino() == metadata.ino()
            && after.ctime() == metadata.ctime()
            && after.ctime_nsec() == metadata.ctime_nsec()
            && after.len() == value.len() as u64,
        "profile_version_link_changed",
    )?;
    Ok(value.as_bytes().to_vec())
}

fn metadata(root: &Path, path: &Path) -> Result<fs::Metadata> {
    fs::symlink_metadata(path).map_err(|error| {
        let kind = match error.kind() {
            io::ErrorKind::NotFound => "not_found",
            io::ErrorKind::PermissionDenied => "permission_denied",
            io::ErrorKind::Interrupted => "interrupted",
            io::ErrorKind::InvalidInput => "invalid_input",
            io::ErrorKind::InvalidData => "invalid_data",
            io::ErrorKind::WouldBlock => "would_block",
            io::ErrorKind::TimedOut => "timed_out",
            _ => "other",
        };
        let mut diagnostic = serde_json::json!({"operation":"symlink_metadata","kind":kind});
        if let Ok(relative) = path.strip_prefix(root) {
            match relative.to_str() {
                Some(value) if value.len() <= 512 && !value.chars().any(char::is_control) => {
                    diagnostic["path"] = value.into();
                }
                _ => {
                    let digest: String = Sha256::digest(relative.as_os_str().as_encoded_bytes())
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect();
                    diagnostic["pathSha256"] = digest.into();
                }
            }
        } else {
            diagnostic["pathRejected"] = true.into();
        }
        format!("profile_hash_metadata:{diagnostic}")
    })
}

pub(super) fn tree_hash(path: &Path) -> Result<String> {
    fn visit(root: &Path, path: &Path, hash: &mut Sha256, entries: &mut usize) -> Result<()> {
        *entries += 1;
        ensure(*entries <= 100000, "profile_tree_too_large")?;
        let metadata = metadata(root, path)?;
        let relative = path
            .strip_prefix(root)
            .map_err(|_| failed("profile_hash_escape"))?;
        if relative == Path::new("RunningChromeVersion") && metadata.file_type().is_symlink() {
            let target = version_target(path, &metadata)?;
            hash.update(relative.as_os_str().as_encoded_bytes());
            hash.update([2]);
            hash.update((target.len() as u64).to_be_bytes());
            hash.update(target);
            return Ok(());
        }
        ensure(
            !metadata.file_type().is_symlink() && (metadata.is_dir() || metadata.is_file()),
            "profile_hash_unsupported_entry",
        )?;
        hash.update(relative.as_os_str().as_encoded_bytes());
        hash.update([u8::from(metadata.is_dir())]);
        if metadata.is_dir() {
            let mut children = fs::read_dir(path)
                .map_err(|_| failed("profile_hash_list"))?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|_| failed("profile_hash_entry"))?;
            children.sort();
            for child in children {
                visit(root, &child, hash, entries)?;
            }
        } else {
            ensure(metadata.nlink() == 1, "profile_hash_hardlink")?;
            hash.update(whole_hash(path)?.as_bytes());
            hash.update(metadata.len().to_be_bytes());
        }
        Ok(())
    }
    let mut hash = Sha256::new();
    visit(path, path, &mut hash, &mut 0)?;
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[test]
fn source_hash_includes_exact_root_version_link_contents_without_following_it() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("RunningChromeVersion");
    let absent = tree_hash(root.path()).unwrap();
    symlink("156.0.8078.48:1", &marker).unwrap();
    let first = tree_hash(root.path()).unwrap();
    assert_ne!(absent, first);
    fs::remove_file(&marker).unwrap();
    symlink("156.0.8078.48:0", &marker).unwrap();
    assert_ne!(tree_hash(root.path()).unwrap(), first);
    assert_eq!(fs::read_link(marker).unwrap(), Path::new("156.0.8078.48:0"));
}

#[test]
fn version_link_exception_rejects_nested_other_and_malformed_links() {
    use std::os::unix::fs::symlink;

    for (name, target) in [
        ("Default/RunningChromeVersion", "156.0.8078.48:1"),
        ("other-link", "156.0.8078.48:1"),
        ("RunningChromeVersion", "/private/156.0.8078.48:1"),
        ("RunningChromeVersion", "../156.0.8078.48:1"),
        ("RunningChromeVersion", "156.0.8078.48:2"),
        ("RunningChromeVersion", "156.0.8078.48"),
        ("RunningChromeVersion", "156.0.999999999999999999999.1:1"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let marker = root.path().join(name);
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        symlink(target, &marker).unwrap();
        assert!(tree_hash(root.path()).is_err(), "{name}: {target}");
        assert_eq!(fs::read_link(marker).unwrap(), Path::new(target));
    }
}

#[test]
fn vanished_entries_fail_with_bounded_relative_path_and_fixed_io_kind() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Default/deleted-entry");
    let failure = metadata(root.path(), &path).unwrap_err();
    let diagnostic: serde_json::Value =
        serde_json::from_str(failure.strip_prefix("profile_hash_metadata:").unwrap()).unwrap();
    assert_eq!(diagnostic["kind"], "not_found");
    assert_eq!(diagnostic["path"], "Default/deleted-entry");
    assert!(!failure.contains(root.path().to_str().unwrap()));
    let sensitive = metadata(root.path(), &root.path().join("bad\nname")).unwrap_err();
    assert!(!sensitive.contains("bad") && sensitive.contains("pathSha256"));
    let outside_root = tempfile::tempdir().unwrap();
    let outside = metadata(root.path(), &outside_root.path().join("absent")).unwrap_err();
    assert!(outside.contains("pathRejected") && !outside.contains("absent"));
}
