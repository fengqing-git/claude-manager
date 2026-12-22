//! Which apps the person muted, kept until they undo it: an empty file for each, named after the
//! account's id, in a private folder beside the daemon's data. A file each, because on macOS
//! every app has a process of its own. Anything else in a file's place counts as unmuted.

use std::io;
use std::path::{Path, PathBuf};

use cm_model::{DesktopApp, InstanceId};
use cm_proto::Event;

use crate::desktop::icon_store::file_name;
use crate::desktop::status::AppKey;
use crate::link::{DaemonLink, LinkEvent};
use crate::linked_window::trust;

const FOLDER: &str = "desktop-muted";

pub(in crate::desktop) fn is_muted(key: AppKey) -> bool {
    folder().is_some_and(|folder| is_kept(&folder, key))
}

pub(in crate::desktop) fn keep(key: AppKey, is_muted: bool) {
    let Some(folder) = folder() else {
        return;
    };
    if is_muted && let Err(error) = cm_platform::create_private_dir(&folder) {
        tracing::debug!(%error, "no folder for muted desktop apps");
        return;
    }
    if let Err(error) = write(&folder, key, is_muted) {
        tracing::info!(%error, "could not keep whether a desktop app is muted");
    }
}

/// Forgets the apps of accounts as they are deleted. Add before the link starts.
pub(crate) fn follow(link: &DaemonLink) {
    link.add_listener(|event| {
        if let LinkEvent::Daemon(Event::InstanceRemoved(removed)) = event
            && let Some(folder) = folder()
        {
            forget(&folder, removed.id);
        }
    });
}

/// `<data>/desktop-muted`; none in a linked window, whose accounts are another computer's.
fn folder() -> Option<PathBuf> {
    if trust::is_guarded() {
        return None;
    }
    let paths = cm_client::Paths::from_env().ok()?;
    Some(paths.data_dir().join(FOLDER))
}

fn file(folder: &Path, key: AppKey) -> PathBuf {
    folder.join(file_name(key, ""))
}

fn is_kept(folder: &Path, key: AppKey) -> bool {
    file(folder, key).is_file()
}

fn write(folder: &Path, key: AppKey, is_muted: bool) -> io::Result<()> {
    let file = file(folder, key);
    if is_muted {
        return std::fs::write(file, b"");
    }
    match std::fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

fn forget(folder: &Path, instance: InstanceId) {
    for app in [DesktopApp::Claude, DesktopApp::Chrome] {
        let _ = write(folder, AppKey::new(instance, app), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_each_app_of_each_account_apart_until_it_is_undone() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let instance = InstanceId::generate();
        let chrome = AppKey::new(instance, DesktopApp::Chrome);
        let others = [
            AppKey::claude(instance),
            AppKey::new(InstanceId::generate(), DesktopApp::Chrome),
        ];
        assert!(!is_kept(folder, chrome));
        write(folder, chrome, true).unwrap();
        write(folder, chrome, true).unwrap();
        assert!(is_kept(folder, chrome));
        assert!(others.iter().all(|key| !is_kept(folder, *key)));

        write(folder, chrome, false).unwrap();
        assert!(!is_kept(folder, chrome));
        assert!(write(folder, chrome, false).is_ok(), "nothing to undo");
    }

    #[test]
    fn says_nothing_of_the_account_but_its_id() {
        let folder = tempfile::tempdir().unwrap();
        let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        write(folder.path(), key, true).unwrap();
        let kept = file(folder.path(), key);
        assert_eq!(std::fs::read(&kept).unwrap(), b"");
        assert_eq!(
            kept.file_name().unwrap().to_str().unwrap(),
            format!("{}-chrome", key.instance.as_uuid().simple())
        );
    }

    #[test]
    fn anything_but_a_file_counts_as_unmuted() {
        let folder = tempfile::tempdir().unwrap();
        let key = AppKey::claude(InstanceId::generate());
        std::fs::create_dir(file(folder.path(), key)).unwrap();
        assert!(!is_kept(folder.path(), key));
        assert!(!is_kept(&folder.path().join("missing"), key));
    }

    #[test]
    fn a_deleted_account_leaves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (gone, stays) = (InstanceId::generate(), InstanceId::generate());
        for instance in [gone, stays] {
            write(folder.path(), AppKey::claude(instance), true).unwrap();
            write(
                folder.path(),
                AppKey::new(instance, DesktopApp::Chrome),
                true,
            )
            .unwrap();
        }
        forget(folder.path(), gone);
        assert!(!is_kept(folder.path(), AppKey::claude(gone)));
        assert!(!is_kept(
            folder.path(),
            AppKey::new(gone, DesktopApp::Chrome)
        ));
        assert!(is_kept(folder.path(), AppKey::claude(stays)));
    }
}
