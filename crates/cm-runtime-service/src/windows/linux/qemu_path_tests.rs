//! Real folders and links with names this computer's code page lacks. Beside each answer of the
//! service stands what Windows opens for a program that only knows the code page, as QEMU does.
#![allow(unsafe_code)]

use std::os::windows::fs::symlink_dir;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::{null, null_mut};

use tempfile::TempDir;
use windows_sys::Win32::Foundation::{ERROR_SHARING_VIOLATION, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileA, FILE_SHARE_DELETE, GetFinalPathNameByHandleA, OPEN_EXISTING, VOLUME_NAME_GUID,
};

use super::*;
use crate::windows::files;
use crate::windows::linux::testing::{AUTHENTICATED_USERS, allow, junction, rename};
use crate::windows::ownership::current_user;

struct Fixture {
    user: String,
    base: PathBuf,
    /// The person's folder, and what QEMU reads as its name.
    name: &'static str,
    read: String,
    _temporary: TempDir,
}

impl Fixture {
    /// `None` on a computer that has every one of these names, as with UTF-8. Any other code page
    /// reads at least one of them as a similar name.
    fn new() -> Option<Self> {
        cm_platform::own_new_files().unwrap();
        let temporary = tempfile::tempdir().unwrap();
        let base = cm_platform::without_verbatim_prefix(&temporary.path().canonicalize().unwrap())
            .join("picked");
        cm_platform::create_private_dir_new(&base).unwrap();
        let as_read = |name: &str| cm_platform::read_in_code_page(name).unwrap();
        let found = ["Łódź", "Ñandú", "Þór", "Ｌｉｎｕｘ"]
            .into_iter()
            .map(|name| (name, as_read(name)))
            .find(|(name, read)| *name != read.as_str() && !read.contains('?'));
        let is_usual = as_read(base.to_str().unwrap()) == base.to_str().unwrap();
        let Some((name, read)) = found.filter(|_| is_usual) else {
            println!("SKIP: this computer's code page has no similar name for any of these");
            return None;
        };
        println!("{name:?} is read as {read:?}");
        make(&base.join(name), "the account's");
        Some(Self {
            user: current_user().unwrap(),
            base,
            name,
            read,
            _temporary: temporary,
        })
    }

    fn folder(&self) -> PathBuf {
        self.base.join(self.name)
    }

    /// What has the name QEMU reads.
    fn mistaken(&self) -> PathBuf {
        self.base.join(&self.read)
    }

    fn disk(&self) -> PathBuf {
        volume_path(&self.folder().join("vm").join("disk.img"))
    }

    fn checked(&self) -> io::Result<Vec<File>> {
        checked(&self.disk(), &self.user)
    }

    /// QEMU gets the account's disk, and the service lets it.
    fn assert_starts(&self) -> Vec<File> {
        assert_eq!(opened_by_qemu(&self.disk()), Some(own(&self.disk())));
        self.checked().unwrap()
    }

    fn assert_refused(&self, expected: Option<Refusal>) {
        let error = self.checked().unwrap_err();
        assert_eq!(refusal(&error), expected, "{error}");
        assert!(!error.to_string().contains("picked"), "{error}");
    }
}

fn refusal(error: &io::Error) -> Option<Refusal> {
    error.get_ref()?.downcast_ref::<Refusal>().copied()
}

fn make(folder: &Path, content: &str) {
    cm_platform::create_private_dir_new(folder).unwrap();
    std::fs::create_dir(folder.join("vm")).unwrap();
    std::fs::write(folder.join("vm").join("disk.img"), content).unwrap();
}

/// As the service names a file it holds.
fn volume_path(path: &Path) -> PathBuf {
    let file = File::open(path).unwrap();
    files::volume_guid_path(&file).unwrap().into()
}

fn own(path: &Path) -> Identity {
    cm_platform::file_identity(&File::open(path).unwrap()).unwrap()
}

/// Windows itself puts the path into the code page and opens what it finds there.
fn opened_by_qemu(path: &Path) -> Option<Identity> {
    let file = File::open(path).unwrap();
    let mut text = vec![0u8; 4096];
    // SAFETY: the file is open and the buffer is as long as passed.
    let length = unsafe {
        GetFinalPathNameByHandleA(
            file.as_raw_handle(),
            text.as_mut_ptr(),
            text.len() as u32,
            VOLUME_NAME_GUID,
        )
    };
    assert!(length > 0 && (length as usize) < text.len());
    // SAFETY: Windows ended the path with a zero byte, as its length above shows.
    let handle = unsafe {
        CreateFileA(
            text.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: the successful call gave this handle to the test.
    let file = unsafe { File::from_raw_handle(handle) };
    Some(cm_platform::file_identity(&file).unwrap())
}

#[test]
fn a_path_qemu_reads_as_it_is_is_not_even_looked_for() {
    let path = Path::new(r"\\?\Volume{0}\no such, folder\disk.img");
    assert!(checked(path, "S-1-5-21-1").unwrap().is_empty());
}

#[test]
fn a_link_with_the_name_qemu_reads_still_starts_linux() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let link = fixture.mistaken();
    junction(&link, &fixture.folder());
    let held = fixture.assert_starts();
    let error = std::fs::rename(&link, fixture.base.join("moved")).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(ERROR_SHARING_VIOLATION as i32));
    drop(held);
    std::fs::remove_dir(&link).unwrap();

    // By way of another link.
    let between = fixture.base.join("between");
    junction(&between, &fixture.folder());
    junction(&link, &between);
    assert_eq!(fixture.assert_starts().len(), 2);
    std::fs::remove_dir(&link).unwrap();

    // A folder of the person's own with the link inside.
    cm_platform::create_private_dir_new(&link).unwrap();
    junction(&link.join("vm"), &fixture.folder().join("vm"));
    assert_eq!(fixture.assert_starts().len(), 2);
    std::fs::remove_dir(link.join("vm")).unwrap();
    std::fs::remove_dir(&link).unwrap();

    // By its name alone.
    if symlink_dir(fixture.name, &link).is_err() {
        println!("SKIP: symbolic links need developer mode");
        return;
    }
    fixture.assert_starts();
}

#[test]
fn anything_else_with_the_name_qemu_reads_is_refused() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    // Nothing has it: QEMU could not start.
    assert_eq!(opened_by_qemu(&fixture.disk()), None);
    fixture.assert_refused(None);
    // A folder with a disk of its own.
    let other = fixture.mistaken();
    make(&other, "another");
    let opened = opened_by_qemu(&fixture.disk()).unwrap();
    assert_ne!(opened, own(&fixture.disk()));
    fixture.assert_refused(Some(Refusal::Elsewhere));
    // A link to one.
    rename(&other, &fixture.base.join("elsewhere"));
    junction(&other, &fixture.base.join("elsewhere"));
    fixture.assert_refused(Some(Refusal::Elsewhere));
    // A link that leads nowhere.
    std::fs::remove_dir(&other).unwrap();
    junction(&other, &other);
    assert_eq!(opened_by_qemu(&fixture.disk()), None);
    fixture.assert_refused(Some(Refusal::Elsewhere));
}

#[test]
fn a_link_others_can_change_is_refused() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    // New folders take this over, as on a second drive.
    allow(&fixture.base, AUTHENTICATED_USERS, "(OI)(CI)(M)");
    junction(&fixture.mistaken(), &fixture.folder());
    fixture.assert_refused(Some(Refusal::ChangeableByOthers));
}

#[test]
fn a_name_without_a_similar_one_is_refused() {
    let temporary = tempfile::tempdir().unwrap();
    // Only a computer set to UTF-8 has it.
    let folder = temporary.path().join("\u{1f4be}");
    make(&folder, "the account's");
    let disk = volume_path(&folder.join("vm").join("disk.img"));
    let is_read = cm_platform::read_in_code_page("\u{1f4be}").unwrap() == "\u{1f4be}";
    assert_eq!(opened_by_qemu(&disk).is_some(), is_read);
    assert_eq!(checked(&disk, &current_user().unwrap()).is_ok(), is_read);
}

#[test]
fn a_comma_qemu_would_end_the_path_at_is_refused() {
    let temporary = tempfile::tempdir().unwrap();
    let name = "a\u{ff0c}b";
    if cm_platform::read_in_code_page(name).unwrap() != "a,b" {
        println!("SKIP: this computer's code page has no similar comma for {name:?}");
        return;
    }
    let folder = temporary.path().join(name);
    make(&folder, "the account's");
    junction(&temporary.path().join("a,b"), &folder);
    let disk = volume_path(&folder.join("vm").join("disk.img"));
    let error = checked(&disk, &current_user().unwrap()).unwrap_err();
    assert_eq!(refusal(&error), Some(Refusal::NotInCodePage), "{error}");
}
