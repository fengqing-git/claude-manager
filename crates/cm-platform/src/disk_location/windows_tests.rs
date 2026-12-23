//! Windows's own rules met by what Windows reports, as the person running the tests. The rules
//! that need no system call are tested beside them.
//!
//! One test looks at this computer's own drives, changing nothing, and is left out unless asked
//! for: `cargo test -p cm-platform every_drive_here -- --ignored --nocapture`.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::MutexGuard;

use super::tests::{chosen, disk, rules};
use super::*;
use crate::std_child_output;
use crate::windows::security::current_sid;

const ROOMY: u64 = 1 << 40;
const EVERYONE: &str = "S-1-1-0";
const AUTHENTICATED_USERS: &str = "S-1-5-11";
const USERS: &str = "S-1-5-32-545";

fn refused(folder: &Path) -> DiskFolderRefusal {
    inspect(folder, &rules(), &disk(ROOMY)).err().unwrap()
}

fn run(program: &str, arguments: &[&str]) -> String {
    let output = std_child_output(Command::new(program).args(arguments)).unwrap();
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    assert!(output.status.success(), "{program} {arguments:?}: {text}");
    text
}

fn icacls(path: &Path, arguments: &[&str]) {
    let mut all = vec![path.to_str().unwrap()];
    all.extend(arguments);
    run("icacls", &all);
}

fn allow(path: &Path, sid: &str, rights: &str) {
    icacls(path, &["/grant", &format!("*{sid}:{rights}")]);
}

fn junction(link: &Path, target: &Path) {
    let [link, target] = [link, target].map(|path| path.to_str().unwrap());
    run("cmd", &["/c", "mklink", "/J", link, target]);
}

/// A drive letter nothing uses, such as `Y:`, and what keeps other tests from taking it.
fn free_letter() -> (String, MutexGuard<'static, ()>) {
    static LETTERS: Mutex<()> = Mutex::new(());
    let turn = LETTERS.lock().unwrap_or_else(PoisonError::into_inner);
    let letter = ('H'..='Z')
        .rev()
        .map(|letter| format!("{letter}:"))
        .find(|letter| {
            let drive = system::volume(&format!("{letter}\\")).unwrap();
            drive.device.is_empty() && drive.kind == 1
        })
        .expect("a free drive letter");
    (letter, turn)
}

struct Alias {
    letter: String,
    _turn: MutexGuard<'static, ()>,
}

impl Alias {
    fn new(folder: &Path) -> Self {
        let (letter, turn) = free_letter();
        run("subst", &[&letter, folder.to_str().unwrap()]);
        Self {
            letter,
            _turn: turn,
        }
    }
}

impl Drop for Alias {
    fn drop(&mut self) {
        let removed = std_child_output(Command::new("subst").args([self.letter.as_str(), "/d"]));
        let is_removed = removed.is_ok_and(|output| output.status.success());
        assert!(is_removed || thread::panicking(), "{} is left", self.letter);
    }
}

#[test]
fn this_computers_system_drive_is_a_drive_like_any_other() {
    let root = format!("{}\\", crate::system_drive().unwrap());
    let drive = system::volume(&root).unwrap();
    windows_rules::judge(&root, &drive).unwrap();
    assert_eq!(drive.file_system, "NTFS");
    assert!(drive.device.starts_with(r"\Device\"), "{drive:?}");
    assert!(drive.available_bytes > 0);
    // Anyone may make folders in its root, but only administrators files, and the root itself
    // is no reason to refuse it.
    if let Err(refused) = check_disk_folder(Path::new(&root), &rules()) {
        assert_eq!(refused.code(), "not_writable");
    }
}

/// Shows what they answer, too.
#[test]
#[ignore = "asks every drive of this computer"]
fn every_drive_here_is_accepted_or_refused_for_a_reason() {
    let system_drive = crate::system_drive().unwrap();
    for letter in ('A'..='Z').map(|letter| format!("{letter}:")) {
        let root = format!("{letter}\\");
        let drive = system::volume(&root);
        if drive
            .as_ref()
            .is_ok_and(|drive| drive.device.is_empty() && !drive.is_hidden)
        {
            continue;
        }
        let judged = drive.as_ref().map(|drive| {
            windows_rules::judge(&root, drive)
                .map_or_else(|refused| refused.code(), |()| "accepted")
        });
        let kind = drive
            .as_ref()
            .map(|drive| (drive.kind, &drive.file_system, drive.flags));
        let checked = check_disk_folder(Path::new(&root), &rules())
            .map(|folder| (folder.is_external, folder.is_encrypted))
            .map_err(|refused| refused.code());
        println!(
            "{letter} {kind:?} judged {judged:?}, checked {checked:?}, external {:?}, encrypted {:?}, \
             others here {}",
            windows_notices::is_external(&letter),
            windows_notices::is_encrypted(Path::new(&root)),
            windows_notices::has_other_users(),
        );
        if letter == system_drive {
            assert_eq!(judged.ok(), Some("accepted"));
            windows_notices::is_external(&letter).unwrap();
        }
    }
}

#[test]
fn whoever_uses_this_computer_is_on_windowss_list_of_profiles() {
    let me = current_sid().unwrap();
    let profiles = crate::home::profiles().unwrap();
    for sid in [me.as_str(), "S-1-5-18"] {
        assert!(profiles.iter().any(|profile| profile == sid), "{sid}");
    }
}

#[test]
fn a_letter_that_stands_for_a_folder_is_refused() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let alias = Alias::new(&folder);
    let root = PathBuf::from(format!("{}\\", alias.letter));
    assert!(root.join("Claude Manager Linux").is_dir());
    let refused = refused(&root);
    assert_eq!(refused.code(), "drive_alias");
    assert_eq!(refused.path(), root);
    let error = disk_facts(&root).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    // Nor does a location answer to it.
    read_disk_location(&root.join("Claude Manager Linux")).unwrap_err();
    assert_eq!(read_disk_location(&made.root).unwrap().id, made.id);
}

#[test]
fn a_letter_without_a_drive_is_a_disk_that_is_not_connected() {
    let (letter, _turn) = free_letter();
    let root = PathBuf::from(format!("{letter}\\"));
    for path in [root.clone(), root.join("folder")] {
        let refused = refused(&path);
        assert_eq!(refused.code(), "disk_missing");
        assert_eq!(refused.path(), root);
    }
    let location = root.join("Claude Manager Linux");
    let error = read_disk_location(&location).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    let error = disk_facts(&location).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn a_link_is_named_wherever_it_is() {
    let (_dir, folder) = chosen();
    let inside = folder.join("inside");
    fs::create_dir(&inside).unwrap();
    let link = folder.with_file_name("link");
    junction(&link, &folder);
    for path in [&link, &link.join("inside")] {
        let refused = refused(path);
        assert_eq!(refused.code(), "link");
        assert_eq!(refused.path(), link);
    }
    // In the location's place, even one that leads to a location.
    let made = prepare(&inside, &rules(), &disk(ROOMY)).unwrap();
    let place = folder.join("Claude Manager Linux");
    junction(&place, &made.root);
    let refused = refused(&folder);
    assert_eq!(refused.code(), "link");
    assert_eq!(refused.path(), place);
    assert_eq!(read_disk_location(&made.root).unwrap().id, made.id);
    for through in [&place, &link.join(r"inside\Claude Manager Linux")] {
        read_disk_location(through).unwrap_err();
    }
    // Junctions go first, so that cleaning up can't follow them.
    fs::remove_dir(&place).unwrap();
    fs::remove_dir(&link).unwrap();
}

#[test]
fn a_folder_others_can_change_is_refused_with_all_in_it() {
    let (_dir, folder) = chosen();
    let inside = folder.join("inside");
    crate::create_private_dir_new(&inside).unwrap();
    allow(&folder, USERS, "(OI)(CI)(RX)");
    assert!(inspect(&inside, &rules(), &disk(ROOMY)).is_ok());
    // As every folder made on a second drive starts out.
    allow(&folder, AUTHENTICATED_USERS, "(OI)(CI)(M)");
    for path in [&folder, &inside] {
        let refused = refused(path);
        assert_eq!(refused.code(), "unsafe_parent");
        assert_eq!(refused.path(), folder);
    }
    // What is only handed down says nothing about the folder itself.
    icacls(&folder, &["/remove:g", &format!("*{AUTHENTICATED_USERS}")]);
    allow(&folder, EVERYONE, "(OI)(CI)(IO)(F)");
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    assert_eq!(read_disk_location(&made.root).unwrap().id, made.id);
}

#[test]
fn a_location_opened_to_others_is_found_and_closed_again() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let marker = made.root.join("location.json");
    let open_up: [&dyn Fn(); 3] = [
        &|| allow(&made.root, USERS, "(OI)(CI)(RX)"),
        &|| allow(&marker, EVERYONE, "(R)"),
        // As a copy made on another disk does, where anyone may change it.
        &|| {
            icacls(&made.root, &["/inheritance:e"]);
            allow(&made.root, AUTHENTICATED_USERS, "(OI)(CI)(M)");
        },
    ];
    for open_up in open_up {
        open_up();
        let error = read_disk_location(&made.root).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        for path in [&folder, &made.root] {
            let found = inspect(path, &rules(), &disk(ROOMY)).unwrap().found;
            assert!(matches!(found, Found::Location(id) if id == made.id));
        }
        let again = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
        assert_eq!((again.id, again.is_new), (made.id, false));
        assert_eq!(read_disk_location(&made.root).unwrap().id, made.id);
    }
}

#[test]
fn folders_this_person_may_not_use_are_told_apart() {
    let (_dir, folder) = chosen();
    let me = current_sid().unwrap();
    // One in which they may look around but make nothing, and one that shows only its attributes.
    for (rights, code) in [("RX", "not_writable"), ("RA", "no_permission")] {
        let only = format!("*{me}:({rights})");
        icacls(&folder, &["/inheritance:r", "/grant:r", &only]);
        let refused = inspect(&folder, &rules(), &disk(ROOMY)).err();
        // Whoever owns a folder may always give themselves more.
        icacls(&folder, &["/reset"]);
        let Some(refused) = refused else {
            println!("SKIP: this session's backup privilege opens every folder");
            return;
        };
        assert_eq!(refused.code(), code);
        assert_eq!(refused.path(), folder);
    }
    assert!(inspect(&folder, &rules(), &disk(ROOMY)).is_ok());
}

#[test]
fn a_name_this_computers_code_page_lacks_is_refused() {
    let (_dir, folder) = chosen();
    // Only UTF-8 has every character.
    let name = "\u{1f4be}";
    let folder = folder.join(name);
    fs::create_dir(&folder).unwrap();
    if crate::read_in_code_page(name).unwrap() == name {
        assert!(inspect(&folder, &rules(), &disk(ROOMY)).is_ok());
        return;
    }
    let refused = refused(&folder);
    assert_eq!(refused.code(), "unsupported_characters");
    assert_eq!(refused.path(), folder.join("Claude Manager Linux"));
}

#[test]
fn nothing_above_a_location_can_be_replaced_while_it_is_made() {
    let (_dir, folder) = chosen();
    let inside = folder.join("inside");
    fs::create_dir(&inside).unwrap();
    let place = inspect(&inside, &rules(), &disk(ROOMY)).unwrap();
    let elsewhere = folder.with_file_name("elsewhere");
    for path in [&folder, &inside] {
        fs::rename(path, &elsewhere).unwrap_err();
    }
    fs::remove_dir(&inside).unwrap_err();
    drop(place);
    fs::rename(&inside, &elsewhere).unwrap();
}

#[test]
fn however_a_folder_is_spelled_it_has_one_location() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let text = folder.to_str().unwrap();
    for spelling in [
        text.to_ascii_uppercase(),
        text.to_ascii_lowercase(),
        text.replace('\\', "/"),
        format!(r"\\?\{text}"),
        format!("{text}\\"),
    ] {
        let found = prepare(Path::new(&spelling), &rules(), &disk(ROOMY)).unwrap();
        let expected = PreparedDiskLocation {
            is_new: false,
            ..made.clone()
        };
        assert_eq!(found, expected, "{spelling}");
    }
}

#[test]
fn a_short_name_becomes_the_long_one() {
    let (_dir, folder) = chosen();
    let long = folder.join("a folder with a long name");
    fs::create_dir(&long).unwrap();
    let output = std_child_output(
        Command::new("cmd")
            .args(["/c", "for", "%I", "in", "(.)", "do", "@echo", "%~sI"])
            .current_dir(&long),
    )
    .unwrap();
    let short = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    // Drives can be told not to keep short names, and `cmd` answers in its own code page.
    if !short.contains('~') || short.contains(char::REPLACEMENT_CHARACTER) {
        println!("SKIP: no short name to try: {short:?}");
        return;
    }
    let place = inspect(Path::new(&short), &rules(), &disk(ROOMY)).unwrap();
    assert_eq!(place.root, long.join("Claude Manager Linux"));
}

#[test]
fn what_windows_says_becomes_a_reason_of_its_own() {
    let code =
        |error| system::refused(Path::new(r"D:\a"), io::Error::from_raw_os_error(error)).code();
    for (error, expected) in [
        (2, "missing"),
        (3, "missing"),
        (5, "no_permission"),
        (15, "disk_missing"),
        (19, "read_only"),
        (21, "disk_missing"),
        (32, "unreadable"),
        (55, "disk_missing"),
        (123, "unusable_name"),
        (206, "path_too_long"),
        (267, "not_a_folder"),
        (433, "disk_missing"),
        (1006, "disk_missing"),
        (1117, "unreadable"),
        (1167, "disk_missing"),
        (1921, "link"),
        (0x8031_0000_u32 as i32, "locked"),
    ] {
        assert_eq!(code(error), expected, "{error}");
    }
}
