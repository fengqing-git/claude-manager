//! Real folders and permissions, as the person running the tests. The rules themselves are in
//! `linux_location_policy_tests.rs`; here each one meets what Windows reports.

use std::error::Error;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::process::Command;
use std::ptr::null;

use tempfile::TempDir;
use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

use super::*;
use crate::linux_location_policy::{Access, Entry};
use crate::windows::container::Sid;
use crate::windows::linux::testing::{AUTHENTICATED_USERS, allow, icacls, junction, rename};
use crate::windows::ownership::current_user;

const EVERYONE: &str = "S-1-1-0";
const USERS: &str = "S-1-5-32-545";
const FILES: [&str; 3] = ["disk.img", "seed.img", "uefi-vars.fd"];

struct Fixture {
    user: String,
    guest: String,
    account: Uuid,
    /// The folder the person picked.
    picked: PathBuf,
    location: PathBuf,
    folder: PathBuf,
    _temporary: TempDir,
}

impl Fixture {
    fn new() -> Self {
        // As every program of the app starts, so files made here are the person's even when
        // elevated.
        cm_platform::own_new_files().unwrap();
        let temporary = tempfile::tempdir().unwrap();
        // `%TEMP%` may hold short names.
        let base = cm_platform::without_verbatim_prefix(&temporary.path().canonicalize().unwrap());
        let picked = base.join("picked");
        cm_platform::create_private_dir_new(&picked).unwrap();
        let location = picked.join("Claude Manager Linux");
        cm_platform::create_private_dir_new(&location).unwrap();
        let account = Uuid::from_u128(7);
        let folder = location.join(account.to_string());
        make_account(&folder);
        let user = current_user().unwrap();
        Self {
            guest: cm_platform::windows_linux_account_sid(&user, account),
            user,
            account,
            picked,
            location,
            folder,
            _temporary: temporary,
        }
    }

    fn open(&self) -> io::Result<Location> {
        self.open_at(&self.location)
    }

    fn open_at(&self, location: &Path) -> io::Result<Location> {
        Location::open(
            location.to_str().unwrap(),
            self.account,
            &self.user,
            &self.guest,
        )
    }

    fn grant(&self, location: &Location) -> io::Result<()> {
        let sid = Sid::text(&self.guest).unwrap();
        location.grant(sid.pointer(), &self.guest, &self.user)
    }

    fn refusal(&self) -> Option<Refusal> {
        refusal(&self.open().err().expect("the location was accepted"))
    }

    /// What the account's Linux may do with its folder and with each of its files.
    fn given(&self) -> Vec<Vec<u32>> {
        let masks = |path: &Path, kind| {
            access(path, kind)
                .entries
                .unwrap()
                .into_iter()
                .filter_map(|entry| match entry {
                    Entry::Allow { sid, mask, .. } if sid == self.guest => Some(mask),
                    _ => None,
                })
                .collect()
        };
        std::iter::once(masks(&self.folder, Kind::Folder))
            .chain(FILES.map(|name| masks(&self.folder.join(name), Kind::File)))
            .collect()
    }
}

fn make_account(folder: &Path) {
    cm_platform::create_private_dir_new(folder).unwrap();
    for name in FILES {
        std::fs::write(folder.join(name), name).unwrap();
    }
}

fn refusal(error: &io::Error) -> Option<Refusal> {
    let mut error: &(dyn Error + 'static) = error;
    loop {
        if let Some(refusal) = error
            .downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
            .and_then(|inner| inner.downcast_ref::<Refusal>())
        {
            return Some(*refusal);
        }
        error = error.source()?;
    }
}

/// Whether a file has a mandatory label, which `icacls` shows in the computer's language but for
/// these letters.
fn is_labelled(path: &Path) -> bool {
    let output = Command::new("icacls").arg(path).output().unwrap();
    String::from_utf8_lossy(&output.stdout).contains("(NW)")
}

/// Lets in the Linux of an account. Windows has no name for it, and `icacls` may want one.
fn let_in(path: &Path, sid: &str, access: u32, inherit: bool) {
    let file = permissions::writable_handle(path, path.is_dir()).unwrap();
    let sid = Sid::text(sid).unwrap();
    permissions::grant(&file, sid.pointer(), access, inherit, None).unwrap();
}

/// Gives a file permissions `icacls` can't make.
fn set_dacl(path: &Path, text: &str) {
    let file = permissions::writable_handle(path, false).unwrap();
    let descriptor = permissions::Descriptor::parse(text).unwrap();
    let (mut present, mut defaulted, mut acl) = (0, 0, null_mut());
    // SAFETY: the descriptor is live and every output is writable.
    let found =
        unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) };
    assert!(found != 0 && present != 0);
    // SAFETY: the file is open with WRITE_DAC, and the list lives as long as its descriptor.
    let status = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null(),
        )
    };
    assert_eq!(status, 0);
}

fn access(path: &Path, kind: Kind) -> Access {
    let file = files::open(path, kind == Kind::Folder).unwrap();
    permissions::read_access(&file).unwrap()
}

#[test]
fn an_accounts_files_open_by_volume_and_only_its_linux_is_let_in() {
    let fixture = Fixture::new();
    let location = fixture.open().unwrap();
    assert_eq!(location.directory, fixture.folder);
    let folder = location.folder.path().unwrap();
    assert!(folder.to_str().unwrap().starts_with(r"\\?\Volume{"));
    for (opened, name) in [&location.disk, &location.seed, &location.variables]
        .into_iter()
        .zip(FILES)
    {
        assert_eq!(opened.path().unwrap(), folder.join(name));
        assert_eq!(
            std::fs::read(opened.path().unwrap()).unwrap(),
            name.as_bytes()
        );
    }
    fixture.grant(&location).unwrap();
    // Nothing the service gives an account lets it into the folder every account shares.
    assert_eq!(
        policy::private(
            &access(&fixture.location, Kind::Folder),
            &fixture.user,
            None,
            Kind::Folder
        ),
        Ok(())
    );
    drop(location);
    let granted = [FOLDER_ACCESS, DISK_ACCESS, SEED_ACCESS, DISK_ACCESS].map(|mask| vec![mask]);
    assert_eq!(fixture.given(), granted);
    // QEMU has low integrity and may write only to what is labelled so.
    assert_eq!(
        FILES.map(|name| is_labelled(&fixture.folder.join(name))),
        [true, false, true]
    );
    // The next start finds what this one gave.
    let again = fixture.open().unwrap();
    fixture.grant(&again).unwrap();
    assert_eq!(fixture.given(), granted);
}

#[test]
fn access_somebody_gets_while_the_files_are_being_prepared_stops_the_start() {
    let fixture = Fixture::new();
    let location = fixture.open().unwrap();
    allow(&fixture.folder.join("disk.img"), USERS, "(R)");
    let error = fixture.grant(&location).unwrap_err();
    assert_eq!(refusal(&error), Some(Refusal::OpenToOthers));
}

#[test]
fn qemu_gets_no_path_outside_the_accounts_folder() {
    let fixture = Fixture::new();
    let location = fixture.open().unwrap();
    let folder = location.folder.path().unwrap();
    location.holds(&folder.join("table.bin")).unwrap();
    for path in [
        folder.clone(),
        folder.join("deeper").join("table.bin"),
        folder.with_file_name("table.bin"),
        fixture.folder.join("table.bin"),
    ] {
        let error = location.holds(&path).unwrap_err();
        assert_eq!(refusal(&error), Some(Refusal::Elsewhere), "{path:?}");
    }
}

#[test]
fn nothing_on_the_way_to_the_disk_can_be_replaced_while_linux_runs() {
    let fixture = Fixture::new();
    let pins = fixture.open().unwrap().into_pins();
    let parent = fixture.picked.parent().unwrap();
    let in_use = ERROR_SHARING_VIOLATION as i32;
    for path in [
        fixture.picked.clone(),
        fixture.location.clone(),
        fixture.folder.clone(),
        fixture.folder.join("disk.img"),
        fixture.folder.join("seed.img"),
        fixture.folder.join("uefi-vars.fd"),
    ] {
        // A folder that only has open files in it answers with another code.
        let error = std::fs::rename(&path, parent.join("swapped")).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(in_use), "{path:?}");
    }
    for name in FILES {
        let error = std::fs::remove_file(fixture.folder.join(name)).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(in_use), "{name}");
    }
    // Another account can still be moved in and out next to it.
    let moving = fixture.location.join(".moving");
    let moved = fixture.location.join(Uuid::from_u128(8).to_string());
    make_account(&moving);
    rename(&moving, &moved);
    std::fs::remove_dir_all(&moved).unwrap();
    drop(pins);
    rename(&fixture.picked, &parent.join("swapped"));
}

#[test]
fn a_folder_above_that_others_can_change_is_refused() {
    let fixture = Fixture::new();
    // As every folder made on a second drive starts out.
    allow(&fixture.picked, AUTHENTICATED_USERS, "(OI)(CI)(M)");
    assert_eq!(fixture.refusal(), Some(Refusal::ChangeableByOthers));
    assert!(icacls(
        &fixture.picked,
        &["/remove:g", &format!("*{AUTHENTICATED_USERS}")]
    ));
    allow(&fixture.picked, USERS, "(OI)(CI)(RX)");
    fixture.open().unwrap();
    // Deleting what is in a folder is enough to replace it.
    allow(&fixture.picked, EVERYONE, "(DC)");
    assert_eq!(fixture.refusal(), Some(Refusal::ChangeableByOthers));
}

#[test]
fn a_location_that_takes_permissions_from_the_folder_above_is_refused() {
    let fixture = Fixture::new();
    let other = fixture.picked.join("Other");
    std::fs::create_dir(&other).unwrap();
    make_account(&other.join(fixture.account.to_string()));
    let error = fixture.open_at(&other).err().unwrap();
    assert_eq!(refusal(&error), Some(Refusal::Inherits));
    // The account's own folder must be cut off as well.
    assert!(icacls(&fixture.folder, &["/inheritance:e"]));
    assert_eq!(fixture.refusal(), Some(Refusal::Inherits));
}

#[test]
fn a_disk_others_can_read_is_refused() {
    for name in [
        None,
        Some("disk.img"),
        Some("seed.img"),
        Some("uefi-vars.fd"),
    ] {
        for sid in [EVERYONE, AUTHENTICATED_USERS, USERS] {
            let fixture = Fixture::new();
            let path = name.map_or(fixture.folder.clone(), |name| fixture.folder.join(name));
            allow(&path, sid, "(R)");
            assert_eq!(
                fixture.refusal(),
                Some(Refusal::OpenToOthers),
                "{name:?} {sid}"
            );
        }
    }
    let fixture = Fixture::new();
    let neighbour = cm_platform::windows_linux_account_sid(&fixture.user, Uuid::from_u128(8));
    let_in(&fixture.folder, &neighbour, FOLDER_ACCESS, false);
    assert_eq!(fixture.refusal(), Some(Refusal::OpenToOthers));
    // The folder all accounts share lets not even this account's Linux in.
    let fixture = Fixture::new();
    let_in(&fixture.location, &fixture.guest, FOLDER_ACCESS, false);
    assert_eq!(fixture.refusal(), Some(Refusal::OpenToOthers));
}

#[test]
fn permissions_only_windows_can_weigh_are_refused() {
    let fixture = Fixture::new();
    let disk = fixture.folder.join("disk.img");
    let user = &fixture.user;
    set_dacl(&disk, &format!("D:P(A;;FA;;;{user})"));
    fixture.open().unwrap();
    // An entry with a condition.
    set_dacl(
        &disk,
        &format!("D:P(A;;FA;;;{user})(XA;;FR;;;WD;(Member_of {{SID(BA)}}))"),
    );
    assert_eq!(fixture.refusal(), Some(Refusal::UnsupportedPermissions));
    // No list at all lets everyone in.
    set_dacl(&disk, "D:NO_ACCESS_CONTROL");
    assert_eq!(fixture.refusal(), Some(Refusal::OpenToOthers));
}

#[test]
fn a_location_or_disk_of_another_owner_is_refused() {
    let fixture = Fixture::new();
    let windows = std::env::var("SystemRoot").unwrap();
    let error = fixture.open_at(Path::new(&windows)).err().unwrap();
    assert_eq!(refusal(&error), Some(Refusal::ForeignOwner));
    if !icacls(
        &fixture.folder.join("disk.img"),
        &["/setowner", "*S-1-5-32-544"],
    ) {
        println!("SKIP: only an elevated administrator can hand a file to that group");
        return;
    }
    assert_eq!(fixture.refusal(), Some(Refusal::ForeignOwner));
}

#[test]
fn a_link_anywhere_on_the_way_is_refused() {
    // The account's folder.
    let fixture = Fixture::new();
    let elsewhere = fixture.picked.join("elsewhere");
    rename(&fixture.folder, &elsewhere);
    junction(&fixture.folder, &elsewhere);
    assert_eq!(fixture.refusal(), Some(Refusal::NotPlain));
    // The location.
    let fixture = Fixture::new();
    let elsewhere = fixture.picked.join("elsewhere");
    rename(&fixture.location, &elsewhere);
    junction(&fixture.location, &elsewhere);
    assert_eq!(fixture.refusal(), Some(Refusal::NotPlain));
    // A folder above it.
    let fixture = Fixture::new();
    let elsewhere = fixture.picked.with_file_name("elsewhere");
    rename(&fixture.picked, &elsewhere);
    junction(&fixture.picked, &elsewhere);
    assert_eq!(fixture.refusal(), Some(Refusal::NotPlain));
    // The disk.
    let fixture = Fixture::new();
    let disk = fixture.folder.join("disk.img");
    let elsewhere = fixture.picked.join("elsewhere");
    rename(&disk, &elsewhere);
    if std::os::windows::fs::symlink_file(&elsewhere, &disk).is_err() {
        println!("SKIP: links to files need developer mode");
        return;
    }
    assert_eq!(fixture.refusal(), Some(Refusal::NotPlain));
}

#[test]
fn a_path_with_two_readings_is_refused_before_anything_opens() {
    let fixture = Fixture::new();
    let name = fixture.location.file_name().unwrap();
    let roundabout = fixture.location.join("..").join(name);
    assert!(roundabout.is_dir());
    let error = fixture.open_at(&roundabout).err().unwrap();
    assert_eq!(refusal(&error), Some(Refusal::Path));
}

#[test]
fn a_folder_qemu_would_take_for_another_is_refused() {
    let fixture = Fixture::new();
    // Only a computer set to UTF-8 has it.
    let name = "\u{1f4be}";
    let picked = fixture.picked.join(name);
    cm_platform::create_private_dir_new(&picked).unwrap();
    let location = picked.join("Claude Manager Linux");
    cm_platform::create_private_dir_new(&location).unwrap();
    make_account(&location.join(fixture.account.to_string()));
    let opened = fixture.open_at(&location);
    if cm_platform::read_in_code_page(name).unwrap() == name {
        opened.unwrap();
    } else {
        let error = opened.err().unwrap();
        assert_eq!(refusal(&error), Some(Refusal::NotInCodePage));
    }
}

#[test]
fn a_file_with_a_second_name_or_of_another_kind_is_refused() {
    let fixture = Fixture::new();
    std::fs::hard_link(
        fixture.folder.join("disk.img"),
        fixture.picked.join("second"),
    )
    .unwrap();
    assert_eq!(fixture.refusal(), Some(Refusal::NotPlain));
    let fixture = Fixture::new();
    std::fs::remove_file(fixture.folder.join("seed.img")).unwrap();
    std::fs::create_dir(fixture.folder.join("seed.img")).unwrap();
    assert!(fixture.open().is_err());
    let fixture = Fixture::new();
    std::fs::remove_dir_all(&fixture.folder).unwrap();
    std::fs::write(&fixture.folder, b"file").unwrap();
    assert_eq!(fixture.refusal(), Some(Refusal::NotPlain));
    let fixture = Fixture::new();
    std::fs::write(fixture.folder.join("uefi-vars.fd"), b"").unwrap();
    assert_eq!(fixture.refusal(), Some(Refusal::Empty));
}

#[test]
fn a_missing_folder_or_file_is_what_windows_says_and_no_refusal() {
    let fixture = Fixture::new();
    std::fs::remove_file(fixture.folder.join("disk.img")).unwrap();
    assert_eq!(fixture.refusal(), None);
    std::fs::remove_dir_all(&fixture.folder).unwrap();
    assert_eq!(fixture.refusal(), None);
    std::fs::remove_dir_all(&fixture.location).unwrap();
    assert_eq!(fixture.refusal(), None);
    assert!(!fixture.location.exists());
}

struct Alias(String);
impl Drop for Alias {
    fn drop(&mut self) {
        let _ = Command::new("subst").args([&self.0, "/d"]).status();
    }
}

#[test]
fn a_letter_that_stands_for_a_folder_is_refused() {
    let fixture = Fixture::new();
    let letter = ('H'..='Z')
        .rev()
        .map(|letter| format!("{letter}:"))
        .find(|letter| drive_target(letter).is_err())
        .expect("a free drive letter");
    let root = format!("{letter}\\");
    assert_eq!(
        policy::fixed(drive_type(&root).unwrap()),
        Err(Refusal::NotFixedDrive)
    );
    let error = open_drive(&letter).err().unwrap();
    assert_eq!(refusal(&error), None);
    let status = Command::new("subst")
        .arg(&letter)
        .arg(&fixture.picked)
        .status()
        .unwrap();
    if !status.success() {
        println!("SKIP: this sign-in may not lend a drive letter");
        return;
    }
    let alias = Alias(letter);
    let location = PathBuf::from(format!("{}\\Claude Manager Linux", alias.0));
    assert!(location.is_dir());
    let error = fixture.open_at(&location).err().unwrap();
    assert_eq!(refusal(&error), Some(Refusal::DriveAlias));
    // Pointed there only after it was asked about, the open folder still tells.
    let error = open_volume(&root).err().unwrap();
    assert_eq!(refusal(&error), Some(Refusal::DriveAlias));
}

#[test]
fn a_drive_somebody_keeps_for_themselves_is_still_judged() {
    let fixture = Fixture::new();
    let held = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&fixture.picked)
        .unwrap();
    assert!(files::open(&fixture.picked, true).is_err());
    let drive = permissions::drive_handle(&fixture.picked).unwrap();
    assert_eq!(
        permissions::read_access(&drive).unwrap().owner,
        fixture.user
    );
    // Unicode names and permissions, as NTFS and ReFS have.
    assert_eq!(volume_flags(&drive).unwrap() & 0xc, 0xc);
    drop(held);
}

#[test]
fn a_short_name_is_refused() {
    let fixture = Fixture::new();
    let output = Command::new("cmd")
        .args(["/c", "for", "%I", "in", "(.)", "do", "@echo", "%~sI"])
        .current_dir(&fixture.location)
        .output()
        .unwrap();
    // Only the last name: the ones before it may be in the console's code page.
    let output = String::from_utf8_lossy(&output.stdout);
    let short = output.trim().rsplit('\\').next().unwrap();
    if !short.contains('~') {
        println!("SKIP: this drive keeps no short names");
        return;
    }
    let short = fixture.location.with_file_name(short);
    assert!(short.is_dir());
    let error = fixture.open_at(&short).err().unwrap();
    assert_eq!(refusal(&error), Some(Refusal::Elsewhere));
}

#[test]
fn wider_access_an_account_had_is_cut_back() {
    const EVERYTHING: u32 = 0x001f_01ff;
    let fixture = Fixture::new();
    let_in(&fixture.folder, &fixture.guest, EVERYTHING, true);
    let seed = fixture.folder.join("seed.img");
    let_in(&seed, &fixture.guest, EVERYTHING, false);
    assert_eq!(fixture.given()[..2], [[EVERYTHING], [EVERYTHING]]);
    let location = fixture.open().unwrap();
    fixture.grant(&location).unwrap();
    let granted = [FOLDER_ACCESS, DISK_ACCESS, SEED_ACCESS, DISK_ACCESS].map(|mask| vec![mask]);
    assert_eq!(fixture.given(), granted);
}

/// Prints what becomes of each drive of this computer; only the system's must be accepted.
#[test]
fn this_computers_drives_are_judged_as_windows_made_them() {
    let user = current_user().unwrap();
    let system = std::env::var("SystemDrive").unwrap();
    let mut is_system_accepted = false;
    for letter in ('A'..='Z').map(|letter| format!("{letter}:")) {
        if drive_target(&letter).is_err() {
            continue;
        }
        let verdict = open_drive(&letter).and_then(|drive| {
            judged(policy::above(
                &permissions::read_access(&drive.file)?,
                &user,
                true,
            ))
        });
        println!("{letter} {verdict:?}");
        is_system_accepted |= letter.eq_ignore_ascii_case(&system) && verdict.is_ok();
    }
    assert!(is_system_accepted);
}
