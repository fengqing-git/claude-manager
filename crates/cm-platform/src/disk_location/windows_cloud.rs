//! Which folders a service keeps in sync with the cloud, told by what is registered with Windows
//! and by OneDrive's settings. What is in them is never read. A service that syncs a plain folder
//! without telling Windows leaves nothing to find.
#![allow(unsafe_code)]

use std::ffi::{OsStr, c_void};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_QUERY_VALUE};
use windows_sys::core::HRESULT;

use super::{DiskFolderRefusal, lies_in};
use crate::shortcut::registry::{Key, Value};
use crate::windows::security::wide;
use crate::without_verbatim_prefix;

/// `HRESULT_FROM_WIN32(ERROR_MORE_DATA)`: there is an answer, longer than the room for it.
const MORE_DATA: HRESULT = 0x8007_00ea_u32 as HRESULT;

/// Refuses the folder `path`, open and spelled by Windows, if it is kept in sync.
pub(super) fn check(path: &Path) -> Result<(), DiskFolderRefusal> {
    if is_in_sync_root(path)
        || onedrive_folders()
            .iter()
            .any(|folder| lies_in(path, folder))
    {
        return Err(DiskFolderRefusal::Cloud {
            path: path.to_owned(),
        });
    }
    Ok(())
}

/// Whether `path` lies in a folder a sync service registered with Windows, as OneDrive does.
fn is_in_sync_root(path: &Path) -> bool {
    type Query = unsafe extern "system" fn(
        path: *const u16,
        kind: i32,
        answer: *mut c_void,
        room: u32,
        written: *mut u32,
    ) -> HRESULT;
    let Ok(path) = wide(path.as_os_str()) else {
        return false;
    };
    let Ok(name) = wide(OsStr::new("cldapi.dll")) else {
        return false;
    };
    // SAFETY: the name is terminated; only System32 is searched, never the current folder.
    let library =
        unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if library.is_null() {
        return false;
    }
    // SAFETY: the library is loaded and the name is terminated.
    let query = unsafe { GetProcAddress(library, c"CfGetSyncRootInfoByPath".as_ptr().cast()) };
    let result = query.map(|query| {
        // SAFETY: this is how `cfapi.h` declares the function.
        let query: Query = unsafe { std::mem::transmute(query) };
        // CF_SYNC_ROOT_BASIC_INFO: the folder's file ID.
        let mut answer = 0i64;
        let mut written = 0;
        // SAFETY: the path is terminated, and both outputs are writable for the sizes given.
        unsafe {
            query(
                path.as_ptr(),
                0,
                (&raw mut answer).cast(),
                size_of::<i64>() as u32,
                &mut written,
            )
        }
    });
    // SAFETY: LoadLibraryExW returned the library, and nothing of it is used any more.
    unsafe { FreeLibrary(library) };
    // Which error says "not in one" depends on whether any service was ever installed.
    result.is_some_and(|result| result >= 0 || result == MORE_DATA)
}

/// The folders of this person's OneDrive accounts, one personal and up to nine of companies.
pub(super) fn onedrive_folders() -> Vec<PathBuf> {
    let companies = (1..=9).map(|number| format!("Business{number}"));
    std::iter::once("Personal".to_owned())
        .chain(companies)
        .filter_map(|account| match onedrive_folder(&account) {
            Ok(folder) => folder,
            Err(error) => {
                tracing::warn!(%error, "could not read which folder OneDrive keeps in sync");
                None
            }
        })
        .collect()
}

fn onedrive_folder(account: &str) -> io::Result<Option<PathBuf>> {
    let key = format!(r"Software\Microsoft\OneDrive\Accounts\{account}");
    let key = match Key::open(HKEY_CURRENT_USER, &key, KEY_QUERY_VALUE) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        key => key?,
    };
    let Some(folder) = key.value("UserFolder")?.filter(Value::is_text) else {
        return Ok(None);
    };
    let folder = PathBuf::from(folder.lossy_text());
    // Spelled as Windows does, which is how the chosen folder is.
    let folder = fs::canonicalize(&folder).map_or(folder, |path| without_verbatim_prefix(&path));
    Ok(Some(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_folder_belongs_to_no_sync_service() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = without_verbatim_prefix(&fs::canonicalize(dir.path()).unwrap());
        assert!(!is_in_sync_root(&folder));
        check(&folder).unwrap();
        check(Path::new(r"C:\")).unwrap();
    }

    #[test]
    #[ignore = "reads which folders this person's OneDrive keeps in sync"]
    fn the_folders_onedrive_uses_here_are_refused() {
        let folders = onedrive_folders();
        println!("OneDrive folders set up here: {}", folders.len());
        for folder in folders {
            for path in [folder.clone(), folder.join("Disks")] {
                assert!(matches!(check(&path), Err(DiskFolderRefusal::Cloud { .. })));
            }
        }
    }
}
