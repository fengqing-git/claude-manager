//! What an SSH client needs to know to reach an account's Linux, read from the account's
//! folder without starting anything.

use std::io::{self, Read};
use std::path::Path;

use super::{LocalSshKeysError, public_key};
use crate::error::{InstanceError, Result};
use crate::store::InstanceRecord;

const KEYS_FOLDER: &str = "keys";
const HOST_KEY_FILE: &str = "host_ed25519.pub";
/// More than any public key line the parser accepts.
const MAX_HOST_KEY_BYTES: u64 = 1024;
const MAX_USER_NAME_LEN: usize = 32;

/// Who to sign in as and how Linux proves it is the account's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestSshIdentity {
    /// The user inside Linux.
    pub user: String,
    /// `ssh-ed25519 <base64>` without a comment, as a `known_hosts` line takes it.
    pub host_key: String,
}

/// The Linux user and the host key recorded when the account in `directory`
/// (`instances/<id>`) was created; `None` when its Linux has not been created yet. Blocks.
pub fn recorded_ssh_identity(directory: &Path) -> Result<Option<GuestSshIdentity>> {
    match is_plain_folder(directory, "checking the account directory")? {
        Some(true) => {}
        Some(false) => return Err(InstanceError::Record("invalid account directory".into())),
        None => return Ok(None),
    }
    let Some(record) = InstanceRecord::load(&directory.join("instance.json"))? else {
        return Ok(None);
    };
    let user = record.guest_user.name;
    if !is_user_name(&user) {
        return Err(InstanceError::Record("invalid Linux user name".into()));
    }
    let keys = directory.join(KEYS_FOLDER);
    if is_plain_folder(&keys, "checking the key directory")? != Some(true) {
        return Err(InstanceError::Record("invalid key directory".into()));
    }
    let mut text = String::new();
    cm_platform::open_without_links(&keys.join(HOST_KEY_FILE))
        .map_err(InstanceError::io("opening the host key"))?
        .take(MAX_HOST_KEY_BYTES)
        .read_to_string(&mut text)
        .map_err(InstanceError::io("reading the host key"))?;
    let line = text.strip_suffix('\n').unwrap_or(&text);
    let data = public_key::key_data(line).map_err(LocalSshKeysError::InvalidHostKey)?;
    Ok(Some(GuestSshIdentity {
        user,
        host_key: format!("ssh-ed25519 {data}"),
    }))
}

/// Whether `path` is a folder and not a link to one; `None` when nothing is there.
fn is_plain_folder(path: &Path, context: &'static str) -> Result<Option<bool>> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(
            metadata.is_dir() && !cm_platform::is_reparse(&metadata),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(InstanceError::io(context)(error)),
    }
}

/// The names `cm_vm::seed` gives Linux users; anything else never reaches an SSH client's
/// configuration.
fn is_user_name(name: &str) -> bool {
    name.len() <= MAX_USER_NAME_LEN
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

#[cfg(test)]
mod tests {
    use cm_vm::seed::GuestUser;

    use super::*;

    fn record(name: &str) -> InstanceRecord {
        let user = GuestUser::from_host(name, 501, 20, Path::new("/Users/someone")).unwrap();
        InstanceRecord::new(
            "20261001-2618".into(),
            &user,
            "aa:bb:cc:00:00:01".into(),
            "test-laptop".into(),
        )
    }

    /// An account folder as `create` leaves it, and the host key it generated.
    fn account(directory: &Path) -> String {
        let keys = cm_guest::keys::create_instance_keys(&directory.join(KEYS_FOLDER)).unwrap();
        record("george")
            .save(&directory.join("instance.json"))
            .unwrap();
        keys.host_public
    }

    #[test]
    fn reads_the_user_and_the_host_key_without_its_comment() {
        let directory = tempfile::tempdir().unwrap();
        let host_public = account(directory.path());
        assert!(host_public.ends_with(" cm-host"), "{host_public}");
        let identity = recorded_ssh_identity(directory.path()).unwrap().unwrap();
        assert_eq!(identity.user, "george");
        assert_eq!(
            Some(identity.host_key.as_str()),
            host_public.strip_suffix(" cm-host")
        );
    }

    #[test]
    fn an_account_without_linux_has_no_identity() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(recorded_ssh_identity(directory.path()).unwrap(), None);
        assert_eq!(
            recorded_ssh_identity(&directory.path().join("missing")).unwrap(),
            None
        );
        // Keys alone are a half-created account.
        cm_guest::keys::create_instance_keys(&directory.path().join(KEYS_FOLDER)).unwrap();
        assert_eq!(recorded_ssh_identity(directory.path()).unwrap(), None);
    }

    #[test]
    fn rejects_a_host_key_that_is_missing_or_not_one_ed25519_key() {
        let directory = tempfile::tempdir().unwrap();
        let host_public = account(directory.path());
        let file = directory.path().join(KEYS_FOLDER).join(HOST_KEY_FILE);
        for content in [
            String::new(),
            "ssh-rsa AAAAB3NzaC1yc2E= cm-host\n".to_owned(),
            format!("{host_public}\n{host_public}\n"),
            format!("no-pty {host_public}\n"),
            format!("{host_public}\n\n"),
            format!("{host_public} {}\n", "x".repeat(2000)),
        ] {
            std::fs::write(&file, &content).unwrap();
            let error = recorded_ssh_identity(directory.path()).unwrap_err();
            assert!(
                matches!(
                    error,
                    InstanceError::LocalSshKeys(LocalSshKeysError::InvalidHostKey(_))
                ),
                "{content:?}: {error:?}"
            );
        }
        std::fs::write(&file, [0xff, 0xfe]).unwrap();
        assert!(matches!(
            recorded_ssh_identity(directory.path()),
            Err(InstanceError::Io { .. })
        ));
        std::fs::remove_file(&file).unwrap();
        assert!(matches!(
            recorded_ssh_identity(directory.path()),
            Err(InstanceError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound
        ));
        std::fs::remove_dir_all(directory.path().join(KEYS_FOLDER)).unwrap();
        assert!(matches!(
            recorded_ssh_identity(directory.path()),
            Err(InstanceError::Record(_))
        ));
    }

    #[test]
    fn rejects_a_recorded_user_name_no_seed_would_write() {
        let directory = tempfile::tempdir().unwrap();
        account(directory.path());
        for name in [
            "",
            "george\nHost *",
            "george smith",
            "George",
            "9lives",
            "-oProxyCommand=id",
            "josé",
            &"a".repeat(MAX_USER_NAME_LEN + 1),
        ] {
            let mut record = record("george");
            record.guest_user.name = name.to_owned();
            record
                .save(&directory.path().join("instance.json"))
                .unwrap();
            assert!(
                matches!(
                    recorded_ssh_identity(directory.path()),
                    Err(InstanceError::Record(_))
                ),
                "{name:?}"
            );
        }
        for name in [
            "a",
            "zoe",
            "u501",
            "build_agent-2",
            &"a".repeat(MAX_USER_NAME_LEN),
        ] {
            assert!(is_user_name(name), "{name:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_linked_folders_and_files() {
        use std::os::unix::fs::symlink;

        let real = tempfile::tempdir().unwrap();
        account(real.path());
        let other = tempfile::tempdir().unwrap();

        let linked_account = other.path().join("account");
        symlink(real.path(), &linked_account).unwrap();
        assert!(matches!(
            recorded_ssh_identity(&linked_account),
            Err(InstanceError::Record(_))
        ));

        let keys = real.path().join(KEYS_FOLDER);
        let file = keys.join(HOST_KEY_FILE);
        let moved = other.path().join(HOST_KEY_FILE);
        std::fs::rename(&file, &moved).unwrap();
        symlink(&moved, &file).unwrap();
        assert!(matches!(
            recorded_ssh_identity(real.path()),
            Err(InstanceError::Io { .. })
        ));

        std::fs::remove_file(&file).unwrap();
        std::fs::rename(&moved, &file).unwrap();
        assert!(recorded_ssh_identity(real.path()).unwrap().is_some());
        let moved_keys = other.path().join(KEYS_FOLDER);
        std::fs::rename(&keys, &moved_keys).unwrap();
        symlink(&moved_keys, &keys).unwrap();
        assert!(matches!(
            recorded_ssh_identity(real.path()),
            Err(InstanceError::Record(_))
        ));
    }
}
