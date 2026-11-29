//! The folder inside `~/.ssh` that Claude Manager owns outright and rewrites whole: the
//! `config` the user's own file includes, a `known_hosts`, and each account's key pair.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use zeroize::Zeroizing;

use super::SshConfigError;
use super::atomic_file::{self, Access};
use super::host_section::{self, Entry, MAX_PRIVATE_KEY_LEN};
use super::user_file::io_error;

const CONFIG_FILE: &str = "config";
const KNOWN_HOSTS_FILE: &str = "known_hosts";
const KEYS_DIR: &str = "keys";
const PUBLIC_KEY_SUFFIX: &str = ".pub";
/// There while the user's own settings file exists only because Claude Manager created it.
const CREATED_MARK: &str = "created-user-config";

/// Makes `dir` hold exactly `entries`. Keys come first and `config`, which names them, last,
/// so an `ssh` reading meanwhile never finds a section without its key.
pub(super) fn write(dir: &Path, folder: &str, entries: &[Entry<'_>]) -> Result<(), SshConfigError> {
    prepare(dir)?;
    let keys = dir.join(KEYS_DIR);
    prepare(&keys)?;
    let mut key_files = Vec::with_capacity(entries.len() * 2);
    for entry in entries {
        // OpenSSH reads a key file only up to its last line break.
        let mut private_key = Zeroizing::new(entry.private_key.as_bytes().to_vec());
        if !private_key.ends_with(b"\n") {
            private_key.push(b'\n');
        }
        put(&keys.join(entry.alias), &private_key)?;
        let public_name = format!("{}{PUBLIC_KEY_SUFFIX}", entry.alias);
        put(
            &keys.join(&public_name),
            format!("{}\n", entry.public_key).as_bytes(),
        )?;
        key_files.extend([entry.alias.to_owned(), public_name]);
    }
    put(
        &dir.join(KNOWN_HOSTS_FILE),
        host_section::known_hosts(entries).as_bytes(),
    )?;
    put(
        &dir.join(CONFIG_FILE),
        host_section::config(entries, folder).as_bytes(),
    )?;
    let key_files: Vec<&str> = key_files.iter().map(String::as_str).collect();
    sweep(&keys, &key_files)?;
    sweep(
        dir,
        &[CONFIG_FILE, KNOWN_HOSTS_FILE, KEYS_DIR, CREATED_MARK],
    )
}

/// The private key `dir` keeps for `alias`, or `None` when no regular file of a key's size
/// is there. Nothing is read through a link.
pub(super) fn private_key(
    dir: &Path,
    alias: &str,
) -> Result<Option<Zeroizing<String>>, SshConfigError> {
    let keys = dir.join(KEYS_DIR);
    if !is_own_folder(dir) || !is_own_folder(&keys) {
        return Ok(None);
    }
    let path = keys.join(alias);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && !crate::is_reparse(&metadata) => {}
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(&path)(error)),
    }
    let file = crate::open_without_links(&path).map_err(io_error(&path))?;
    // Room for the whole key at once, so no copy of it is left behind by a growing buffer.
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_PRIVATE_KEY_LEN + 1));
    file.take(MAX_PRIVATE_KEY_LEN as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error(&path))?;
    if bytes.is_empty() || bytes.len() > MAX_PRIVATE_KEY_LEN {
        return Ok(None);
    }
    Ok(std::str::from_utf8(&bytes)
        .ok()
        .map(|text| Zeroizing::new(text.to_owned())))
}

/// Deletes `dir` and everything in it. Anything else under that name is not Claude
/// Manager's and stays.
pub(super) fn remove(dir: &Path) -> Result<(), SshConfigError> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.is_dir() && !crate::is_reparse(&metadata) => {
            fs::remove_dir_all(dir).map_err(io_error(dir))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(dir)(error)),
    }
}

/// Records that the user's settings file was created by Claude Manager.
pub(super) fn mark_config_created(dir: &Path) -> Result<(), SshConfigError> {
    prepare(dir)?;
    put(&dir.join(CREATED_MARK), b"")
}

pub(super) fn forget_config_created(dir: &Path) -> Result<(), SshConfigError> {
    if !is_own_folder(dir) {
        return Ok(());
    }
    let mark = dir.join(CREATED_MARK);
    atomic_file::remove_if_present(&mark).map_err(io_error(&mark))
}

pub(super) fn is_config_created(dir: &Path) -> bool {
    is_own_folder(dir)
        && fs::symlink_metadata(dir.join(CREATED_MARK)).is_ok_and(|metadata| metadata.is_file())
}

/// A folder, not a link to one.
fn is_own_folder(dir: &Path) -> bool {
    fs::symlink_metadata(dir)
        .is_ok_and(|metadata| metadata.is_dir() && !crate::is_reparse(&metadata))
}

/// Creates `dir` for the user alone, or tightens it. A link or a file under that name is
/// refused: the keys would land wherever it leads.
fn prepare(dir: &Path) -> Result<(), SshConfigError> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.is_dir() && !crate::is_reparse(&metadata) => {}
        Ok(_) => {
            return Err(SshConfigError::NotAFolder {
                path: dir.to_owned(),
            });
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(dir)(error)),
    }
    crate::create_private_dir(dir).map_err(|error| io_error(dir)(io::Error::other(error)))?;
    crate::check_private_directory(dir).map_err(io_error(dir))
}

fn put(path: &Path, contents: &[u8]) -> Result<(), SshConfigError> {
    atomic_file::replace(path, contents, Access::Private).map_err(io_error(path))
}

/// Deletes everything in `dir` but `keep`: keys of accounts that lost SSH access, and
/// whatever a crash left behind. Names compare as the file systems of macOS and Windows do.
fn sweep(dir: &Path, keep: &[&str]) -> Result<(), SshConfigError> {
    for entry in fs::read_dir(dir).map_err(io_error(dir))? {
        let entry = entry.map_err(io_error(dir))?;
        let name = entry.file_name();
        if keep.iter().any(|kept| is_same_name(&name, kept)) {
            continue;
        }
        let path = entry.path();
        let file_type = entry.file_type().map_err(io_error(&path))?;
        let removed = if file_type.is_dir() {
            fs::remove_dir_all(&path)
        } else if cfg!(windows) && file_type.is_symlink() {
            // Windows deletes a link to a folder as a folder.
            fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))
        } else {
            fs::remove_file(&path)
        };
        removed.map_err(io_error(&path))?;
    }
    Ok(())
}

fn is_same_name(name: &OsStr, kept: &str) -> bool {
    name.to_str()
        .is_some_and(|name| name.eq_ignore_ascii_case(kept))
}
