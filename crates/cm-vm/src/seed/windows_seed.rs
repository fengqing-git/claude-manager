//! Retires the known Windows bootstrap without regenerating account identity or keys.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use fatfs::{FatType, FileSystem, FsOptions};
use serde::Deserialize;
use serde_json::value::RawValue;
use uuid::Uuid;
use zeroize::Zeroizing;

#[path = "windows_seed_bridge.rs"]
mod bridge_refresh;
#[path = "windows_seed_cloud.rs"]
mod cloud;
#[path = "windows_seed_fat.rs"]
mod fat;

use super::windows_bootstrap;
use crate::VmError;

const SEED_BYTES: u64 = 128 << 20;
const USER_DATA_LIMIT: usize = 128 << 10;

/// Brings the seed of account `instance` up to this release before it boots. `identity` is the
/// account whose id the seed's `meta-data` names: the account's own, or a copy's source.
pub(crate) fn migrate(
    path: &Path,
    instance: Uuid,
    identity: Uuid,
    bridge: &super::GuestBridge,
) -> Result<bool, VmError> {
    migrate_with(path, instance, identity, Some(bridge), replace)
}

/// After `migrate`: the seed opened so that nobody can write, replace or delete it until the
/// handle closes (QEMU still reads it), and checked again through that handle. Held until QEMU
/// exits, it makes what QEMU boots the seed that was checked.
pub(crate) fn hold(
    path: &Path,
    instance: Uuid,
    bridge: &super::GuestBridge,
) -> Result<File, VmError> {
    let mut held = open_seed(path, Sharing::ReadOnly)?;
    fat::check(&mut held)?;
    let raw = read_user_data(&mut held)?;
    let current = bridge_refresh::refresh(&mut held, bridge, false)?;
    // A bootstrap still due or an unlisted bridge means the seed changed after `migrate`.
    if update_user_data(&raw, instance)?.is_some()
        || current.is_some_and(|hash| !bridge.previous_helpers.contains(&hash))
    {
        return Err(invalid());
    }
    Ok(held)
}

/// Hands a copied seed to the copy's new account id, which the guest bridge proves to the host at
/// every boot. `meta-data` keeps its id, so cloud-init does not provision the copied Linux again.
pub fn rebind_copy(path: &Path, source: Uuid, target: Uuid) -> Result<(), VmError> {
    rewrite(
        path,
        None,
        |raw| rebind_user_data(raw, source, target),
        None,
        replace,
    )
    .map(drop)
}

fn migrate_with(
    path: &Path,
    instance: Uuid,
    identity: Uuid,
    bridge: Option<&super::GuestBridge>,
    commit: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<bool, VmError> {
    rewrite(
        path,
        Some(identity),
        |raw| update_user_data(raw, instance),
        bridge,
        commit,
    )
}

/// Logs and counts what in the seed's cloud-init files is not as Claude Manager writes it; the
/// seed boots anyway in 0.1.47 (`windows_seed_cloud.rs`). Names only the checks.
fn report_cloud_init(file: &mut File, raw: &[u8], identity: Option<Uuid>) -> Result<(), VmError> {
    let mut found = cloud::findings(file, identity)?;
    if let Some(json) = raw.strip_prefix(b"#cloud-config\n") {
        found.extend(cloud::user_data_findings(json));
    }
    if !found.is_empty() {
        cloud::record(&found);
        let checks = found
            .iter()
            .map(|finding| finding.name())
            .collect::<Vec<_>>()
            .join(", ");
        tracing::warn!(
            checks,
            "a Windows seed's cloud-init files are not what Claude Manager writes; it boots as before (these checks only warn in 0.1.47)"
        );
    }
    Ok(())
}

/// How often each cloud-init check found a difference since this process started.
pub fn cloud_init_findings() -> Vec<(&'static str, u64)> {
    cloud::counts()
}

fn rewrite(
    path: &Path,
    identity: Option<Uuid>,
    user_data: impl FnOnce(&[u8]) -> Result<Option<Zeroizing<Vec<u8>>>, VmError>,
    bridge: Option<&super::GuestBridge>,
    commit: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<bool, VmError> {
    // Checking what is there: anything unexpected may be tampering and stops the start.
    let parent = path.parent().ok_or_else(invalid)?;
    cm_platform::check_owned_directory(parent)
        .map_err(VmError::io("checking Windows seed directory"))?;
    let mut original = open_seed(path, Sharing::Replaceable)?;
    let file_identity = cm_platform::file_identity(&original)
        .map_err(VmError::io("recording Windows seed identity"))?;
    fat::check(&mut original)?;
    let raw = read_user_data(&mut original)?;
    report_cloud_init(&mut original, &raw, identity)?;
    let updated = user_data(&raw)?;
    // The hash of the seed's own bridge when the signed one is to replace it.
    let current = bridge
        .map(|bridge| bridge_refresh::refresh(&mut original, bridge, false))
        .transpose()?
        .flatten();
    if updated.is_none() && current.is_none() {
        return Ok(false);
    }
    let checked = Checked {
        path,
        parent,
        file_identity,
        raw: &raw,
        updated: updated.as_ref(),
        bridge: bridge.filter(|_| current.is_some()),
    };
    match checked.replace(original, commit) {
        Ok(()) => Ok(true),
        // Only a newer bridge was due, the seed's own is one an earlier official release
        // shipped, the host could not make, save or swap in the update, and the seed is still
        // the one just checked: that bridge boots as before and the next start tries again
        // (owner's call, 2026-11-27). Anything else stops the start.
        Err(Replacement::HostIo(error))
            if keeps_seed(updated.is_some(), current, bridge) && checked.is_unchanged() =>
        {
            let cause = std::error::Error::source(&error).map(ToString::to_string);
            tracing::warn!(%error, cause, "kept the Linux guest bridge in the seed; updating it failed and is retried at the next start");
            Ok(false)
        }
        Err(Replacement::HostIo(error)) => Err(error),
        Err(Replacement::Refused | Replacement::Swapped) => Err(invalid()),
    }
}

/// Whether the start may go on with the seed as it is once the host's own I/O stopped the
/// update: only when no bootstrap update was due, and only when the seed's bridge is one an
/// earlier official release shipped (a seed's `cm-checksums` names whatever bridge it holds, so
/// it proves nothing).
fn keeps_seed(
    bootstrap_due: bool,
    current: Option<[u8; 32]>,
    bridge: Option<&super::GuestBridge>,
) -> bool {
    !bootstrap_due
        && current.is_some_and(|hash| {
            bridge.is_some_and(|bridge| bridge.previous_helpers.contains(&hash))
        })
}

/// A seed whose contents passed the checks, and what its replacement must hold.
struct Checked<'a> {
    path: &'a Path,
    parent: &'a Path,
    file_identity: (u64, u64),
    raw: &'a [u8],
    updated: Option<&'a Zeroizing<Vec<u8>>>,
    bridge: Option<&'a super::GuestBridge>,
}

enum Replacement {
    /// The host could not make, save or swap in the replacement (creating, protecting,
    /// copying, syncing or renaming it); the checked seed is still in place.
    HostIo(VmError),
    /// The replacement is not what it must be: something in the seed's volume caused it.
    Refused,
    /// Another file took the seed's place meanwhile.
    Swapped,
}

fn host(context: &'static str) -> impl FnOnce(io::Error) -> Replacement {
    move |error| Replacement::HostIo(VmError::io(context)(error))
}

fn refused<T>(_: T) -> Replacement {
    Replacement::Refused
}

impl Checked<'_> {
    fn replace(
        &self,
        mut original: File,
        commit: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> Result<(), Replacement> {
        remove_stale_partials(self.parent);
        let temporary = self.parent.join(format!(
            "{PARTIAL_PREFIX}{}{PARTIAL_SUFFIX}",
            Uuid::new_v4()
        ));
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
            options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
        }
        let mut output = options
            .open(&temporary)
            .map_err(host("creating private Windows seed replacement"))?;
        let mut cleanup = Partial(Some(temporary.clone()));
        cm_platform::protect_private_file(&temporary, &output)
            .and_then(|()| cm_platform::check_private_file(&output))
            .map_err(host("protecting Windows seed replacement"))?;
        original
            .seek(SeekFrom::Start(0))
            .map_err(host("rewinding Windows seed"))?;
        if io::copy(&mut original, &mut output).map_err(host("copying Windows seed"))? != SEED_BYTES
        {
            return Err(Replacement::Refused);
        }
        output
            .seek(SeekFrom::Start(0))
            .map_err(host("rewinding Windows seed replacement"))?;
        if let Some(updated) = self.updated {
            write_user_data(&mut output, updated).map_err(refused)?;
        }
        if let Some(bridge) = self.bridge {
            bridge_refresh::refresh(&mut output, bridge, true).map_err(refused)?;
        }
        output
            .sync_all()
            .map_err(host("saving Windows seed replacement"))?;
        // Read back through fatfs, whose errors the volume's contents can cause: none of them
        // is the host's.
        let expected = self.updated.map_or(self.raw, |updated| updated.as_slice());
        fat::check(&mut output).map_err(refused)?;
        if read_user_data(&mut output).map_err(refused)?.as_slice() != expected
            || self
                .bridge
                .map(|bridge| bridge_refresh::refresh(&mut output, bridge, false))
                .transpose()
                .map_err(refused)?
                .flatten()
                .is_some()
        {
            return Err(Replacement::Refused);
        }
        // Still exactly a seed's size: fatfs writes where the volume's boot sector says.
        if output
            .metadata()
            .map_err(host("inspecting Windows seed replacement"))?
            .len()
            != SEED_BYTES
        {
            return Err(Replacement::Refused);
        }
        if !self.is_unchanged() {
            return Err(Replacement::Swapped);
        }
        // Windows refuses to replace an open target even with FILE_SHARE_DELETE.
        drop(original);
        drop(output);
        commit(&temporary, self.path).map_err(host("replacing Windows seed"))?;
        cleanup.0 = None;
        Ok(())
    }

    /// The seed's path still names the file that was checked.
    fn is_unchanged(&self) -> bool {
        open_seed(self.path, Sharing::Replaceable)
            .and_then(|current| {
                cm_platform::file_identity(&current)
                    .map_err(VmError::io("rechecking Windows seed identity"))
            })
            .is_ok_and(|current| current == self.file_identity)
    }
}

const PARTIAL_PREFIX: &str = ".cm-seed-";
const PARTIAL_SUFFIX: &str = ".partial";

/// Replacements a start that died left behind, 128 MiB each. One account's starts never run at
/// once, so none of them is still being written. Links are removed, never followed.
fn remove_stale_partials(directory: &Path) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.take(4096).flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with(PARTIAL_PREFIX)
            && name.ends_with(PARTIAL_SUFFIX)
            && entry
                .file_type()
                .is_ok_and(|kind| kind.is_file() || kind.is_symlink())
            && let Err(error) = std::fs::remove_file(entry.path())
        {
            tracing::warn!(%error, "could not remove an unfinished Windows seed replacement");
        }
    }
}

struct Partial(Option<PathBuf>);
impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[derive(Clone, Copy)]
enum Sharing {
    /// Others may read it, and the migration may replace it once this handle closes.
    Replaceable,
    /// Others may only read it: no writing, renaming or deleting while this handle is open.
    ReadOnly,
}

fn open_seed(path: &Path, sharing: Sharing) -> Result<File, VmError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = sharing;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
        };
        options
            .share_mode(match sharing {
                Sharing::Replaceable => FILE_SHARE_READ | FILE_SHARE_DELETE,
                Sharing::ReadOnly => FILE_SHARE_READ,
            })
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options
        .open(path)
        .map_err(VmError::io("opening Windows seed for migration"))?;
    let metadata = file
        .metadata()
        .map_err(VmError::io("inspecting Windows seed"))?;
    if !metadata.is_file() || metadata.len() != SEED_BYTES {
        return Err(invalid());
    }
    cm_platform::check_owned_file(&file).map_err(VmError::io("checking Windows seed access"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(invalid());
        }
    }
    #[cfg(windows)]
    {
        super::super::qemu::windows::verify_regular(&file)
            .and_then(|()| windows::check_owner(&file))
            .map_err(VmError::io("checking Windows seed owner"))?;
    }
    Ok(file)
}

fn read_user_data(file: &mut File) -> Result<Zeroizing<Vec<u8>>, VmError> {
    file.rewind()
        .map_err(VmError::io("rewinding Windows seed"))?;
    let volume = FileSystem::new(file, FsOptions::new())
        .map_err(VmError::io("reading Windows seed filesystem"))?;
    if volume.fat_type() != FatType::Fat16 || volume.volume_label() != "CIDATA" {
        return Err(invalid());
    }
    let mut raw = Zeroizing::new(Vec::with_capacity(USER_DATA_LIMIT + 1));
    volume
        .root_dir()
        .open_file("user-data")
        .and_then(|file| file.take(USER_DATA_LIMIT as u64 + 1).read_to_end(&mut raw))
        .map_err(VmError::io("reading Windows seed configuration"))?;
    if raw.len() > USER_DATA_LIMIT {
        return Err(invalid());
    }
    Ok(raw)
}

fn write_user_data(file: &mut File, updated: &[u8]) -> Result<(), VmError> {
    let volume = FileSystem::new(file, FsOptions::new())
        .map_err(VmError::io("opening Windows seed replacement filesystem"))?;
    {
        let root = volume.root_dir();
        let mut user_data = root.open_file("user-data").map_err(VmError::io(
            "opening Windows seed replacement configuration",
        ))?;
        user_data
            .write_all(updated)
            .and_then(|()| user_data.truncate())
            .map_err(VmError::io("updating Windows seed bootstrap"))?;
    }
    volume
        .unmount()
        .map_err(VmError::io("closing Windows seed replacement filesystem"))
}

#[derive(Deserialize)]
struct Document<'a> {
    #[serde(borrow)]
    bootcmd: &'a RawValue,
    #[serde(borrow)]
    write_files: &'a RawValue,
}

#[derive(Deserialize)]
struct WrittenFile<'a> {
    path: &'a str,
    #[serde(borrow)]
    content: &'a RawValue,
}

#[derive(Deserialize)]
struct Identity {
    format: u32,
    instance_id: String,
    uid: u32,
    gid: u32,
}

fn update_user_data(raw: &[u8], instance: Uuid) -> Result<Option<Zeroizing<Vec<u8>>>, VmError> {
    let json = raw.strip_prefix(b"#cloud-config\n").ok_or_else(invalid)?;
    let document: Document<'_> = serde_json::from_slice(json).map_err(|_| invalid())?;
    let files: Vec<WrittenFile<'_>> =
        serde_json::from_str(document.write_files.get()).map_err(|_| invalid())?;
    let mut identities = files.iter().filter(|file| file.path == "/etc/cm/seed.json");
    let identity = identities.next().ok_or_else(invalid)?;
    if identities.next().is_some() {
        return Err(invalid());
    }
    let text: String = serde_json::from_str(identity.content.get()).map_err(|_| invalid())?;
    let identity: Identity = serde_json::from_str(&text).map_err(|_| invalid())?;
    if instance.is_nil()
        || identity.format != 1
        || identity.instance_id != format!("cm-{instance}")
        || !(1..60_000).contains(&identity.uid)
        || !(1..60_000).contains(&identity.gid)
    {
        return Err(invalid());
    }
    let mut commands: Vec<Vec<String>> =
        serde_json::from_str(document.bootcmd.get()).map_err(|_| invalid())?;
    let group = format!(
        "getent group {0} >/dev/null || groupadd -g {0} cmhost",
        identity.gid
    );
    if commands.len() != 3
        || commands[0] != ["mkdir", "-p", "/Users"]
        || commands[1] != ["sh", "-c", &group]
        || commands[2].len() != 3
        || commands[2][..2] != ["sh", "-c"]
    {
        return Err(invalid());
    }
    let updated_script = windows_bootstrap::script(instance, identity.uid, identity.gid);
    if commands[2][2] == updated_script {
        return Ok(None);
    }
    if commands[2][2] != windows_bootstrap::LEGACY_SCRIPT {
        return Err(invalid());
    }
    commands[2][2] = updated_script;
    let replacement = serde_json::to_vec(&commands).map_err(|_| invalid())?;
    let start = (document.bootcmd.get().as_ptr() as usize)
        .checked_sub(raw.as_ptr() as usize)
        .ok_or_else(invalid)?;
    let end = start
        .checked_add(document.bootcmd.get().len())
        .filter(|end| *end <= raw.len())
        .ok_or_else(invalid)?;
    let length = raw.len() - (end - start) + replacement.len();
    if length > USER_DATA_LIMIT {
        return Err(invalid());
    }
    let mut updated = Zeroizing::new(Vec::with_capacity(length));
    updated.extend_from_slice(&raw[..start]);
    updated.extend_from_slice(&replacement);
    updated.extend_from_slice(&raw[end..]);
    Ok(Some(updated))
}

fn rebind_user_data(
    raw: &[u8],
    source: Uuid,
    target: Uuid,
) -> Result<Option<Zeroizing<Vec<u8>>>, VmError> {
    if source == target {
        return Err(invalid());
    }
    update_user_data(raw, source)?;
    let (from, to) = (source.to_string(), target.to_string());
    let mut updated = Zeroizing::new(raw.to_vec());
    let mut offset = 0;
    while let Some(found) = updated[offset..]
        .windows(from.len())
        .position(|part| part == from.as_bytes())
    {
        let start = offset + found;
        offset = start + from.len();
        updated[start..offset].copy_from_slice(to.as_bytes());
    }
    update_user_data(&updated, target)?;
    Ok(Some(updated))
}

fn invalid() -> VmError {
    VmError::InvalidSpec("unrecognized or unsafe Windows bridge seed; left unchanged".into())
}

#[cfg(not(windows))]
fn replace(source: &Path, target: &Path) -> io::Result<()> {
    std::fs::rename(source, target)
}
#[cfg(windows)]
use windows::replace;
#[cfg(test)]
#[path = "windows_seed_tests.rs"]
mod tests;
#[cfg(windows)]
#[path = "windows_seed_windows.rs"]
mod windows;
