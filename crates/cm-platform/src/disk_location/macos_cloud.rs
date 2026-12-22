//! Which folders a service keeps in sync with the cloud, told by where they are and by the marks
//! the system puts on them. What is in them is never read. A service that syncs a plain folder
//! without telling the system leaves nothing to find.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsUbiquitousItemKey};

use super::{DiskFolderRefusal, lies_in, system, within};

/// Below the home folder: iCloud Drive, and where the system puts what other services sync.
const PLACES: [&str; 2] = ["Library/Mobile Documents", "Library/CloudStorage"];
/// On the top folder of everything that is synced, such as Desktop and Documents when iCloud
/// Drive keeps them; the second one until macOS 14. Programs can't set them.
const MARKS: &[&CStr] = &[
    c"com.apple.file-provider-domain-id",
    c"com.apple.icloud.desktop",
    #[cfg(test)]
    c"com.example.synced",
];
/// The sync service answers in a millisecond, unless it hangs.
const SERVICE_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether `path` is where synced folders are, before anything there is opened: opening them
/// asks the person for permission.
pub(super) fn is_in_synced_place(path: &Path) -> bool {
    crate::user_home_dir().is_ok_and(|home| is_synced_below(path, &home))
}

fn is_synced_below(path: &Path, home: &Path) -> bool {
    PLACES.iter().any(|place| lies_in(path, &home.join(place)))
}

/// Refuses the folder `path`, open and spelled by the system, if it is kept in sync.
pub(super) fn check(path: &Path) -> Result<(), DiskFolderRefusal> {
    let is_claimed = || {
        is_ubiquitous(path).unwrap_or_else(|| {
            tracing::warn!("the sync service did not say whether it keeps a folder");
            false
        })
    };
    if is_in_synced_place(path) || is_marked(path)? || is_claimed() {
        return Err(DiskFolderRefusal::Cloud {
            path: path.to_owned(),
        });
    }
    Ok(())
}

/// Whether `path` or a folder above it carries a mark.
fn is_marked(path: &Path) -> Result<bool, DiskFolderRefusal> {
    for folder in path.ancestors() {
        for mark in MARKS {
            match has_attribute(folder, mark) {
                Ok(false) => {}
                Ok(true) => return Ok(true),
                // Someone else's folder: nothing this person syncs is above theirs.
                Err(error) if error.raw_os_error() == Some(libc::EACCES) => {}
                Err(error) => return Err(system::refused(folder, error)),
            }
        }
    }
    Ok(false)
}

fn has_attribute(path: &Path, name: &CStr) -> io::Result<bool> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: both strings are terminated, and without a buffer only the size is asked for.
    let size = unsafe {
        libc::getxattr(
            path.as_ptr(),
            name.as_ptr(),
            std::ptr::null_mut(),
            0,
            0,
            libc::XATTR_NOFOLLOW,
        )
    };
    if size >= 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOATTR | libc::ENOTSUP) => Ok(false),
        _ => Err(error),
    }
}

/// Whether the sync service itself claims the folder, as it does wherever it keeps one; `None`
/// when it gives no answer.
fn is_ubiquitous(path: &Path) -> Option<bool> {
    let text = path.to_str()?.to_owned();
    within(SERVICE_TIMEOUT, move || {
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&text), true);
            let mut value: Option<Retained<AnyObject>> = None;
            // SAFETY: the key's value is a number, which is looked at only as such.
            unsafe { url.getResourceValue_forKey_error(&mut value, NSURLIsUbiquitousItemKey) }
                .ok()?;
            // Of folders it knows nothing about, it says nothing.
            value.map_or(Some(false), |value| {
                Some(value.downcast::<NSNumber>().ok()?.as_bool())
            })
        })
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn synced_folders_are_known_by_their_place() {
        let home = Path::new("/Users/alice");
        for path in [
            "/Users/alice/Library/Mobile Documents",
            "/Users/alice/Library/Mobile Documents/com~apple~CloudDocs/Disks",
            "/Users/alice/library/cloudstorage/OneDrive-Personal",
            "/Users/alice/Library/CloudStorage/Dropbox/Disks",
        ] {
            assert!(is_synced_below(Path::new(path), home), "{path}");
        }
        for path in [
            "/Users/alice/Library",
            "/Users/alice/Library/Mobile Documents (old)",
            "/Users/alice/Documents",
            "/Users/bob/Library/CloudStorage/Dropbox",
            "/Volumes/Work/Library/CloudStorage",
        ] {
            assert!(!is_synced_below(Path::new(path), home), "{path}");
        }
    }

    #[test]
    fn a_mark_counts_for_everything_below_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let top = std::fs::canonicalize(dir.path()).unwrap().join("synced");
        let deep = top.join("one/two");
        std::fs::create_dir_all(&deep).unwrap();
        check(&deep).unwrap();
        // The system's own marks can't be set, so tests have one more.
        let output = crate::std_child_output(
            Command::new("/usr/bin/xattr")
                .args(["-w", "com.example.synced", "1"])
                .arg(&top),
        );
        assert!(output.unwrap().status.success());
        for path in [&top, &deep] {
            let refused = check(path).unwrap_err();
            assert_eq!(refused.code(), "cloud");
            assert_eq!(refused.path(), path);
        }
        check(top.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_sync_service_claims_no_local_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(is_ubiquitous(&folder), Some(false));
    }
}
