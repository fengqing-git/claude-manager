use super::*;
use crate::startup_diagnostics::StartupRejection;

const USER: &str = "S-1-5-21-1-2-3-1001";
const NEIGHBOUR: &str = "S-1-5-21-1-2-3-1002";
const GUEST: &str = "S-1-5-21-11-12-13-14";
const OTHER_GUEST: &str = "S-1-5-21-21-22-23-24";
const EVERYONE: &str = "S-1-1-0";
const AUTHENTICATED_USERS: &str = "S-1-5-11";
const USERS: &str = "S-1-5-32-545";

const FULL: u32 = 0x001f_01ff;
const MODIFY: u32 = 0x0013_01bf;
const READ: u32 = 0x0012_00a9;
const READ_WRITE: u32 = 0x0012_019f;

const VOLUME: &str = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\";

fn allow(sid: &str, mask: u32) -> Entry {
    Entry::Allow {
        sid: sid.to_owned(),
        mask,
        is_inherit_only: false,
    }
}

fn for_children(sid: &str, mask: u32) -> Entry {
    Entry::Allow {
        sid: sid.to_owned(),
        mask,
        is_inherit_only: true,
    }
}

fn access(owner: &str, entries: Vec<Entry>) -> Access {
    Access {
        owner: owner.to_owned(),
        is_protected: true,
        entries: Some(entries),
    }
}

/// What Windows puts on the root of a second drive it formats.
fn data_drive() -> Access {
    let mut drive = access(
        SYSTEM,
        vec![
            for_children(AUTHENTICATED_USERS, 0xe001_0000),
            allow(AUTHENTICATED_USERS, MODIFY),
            allow(SYSTEM, FULL),
            for_children(SYSTEM, 0x1000_0000),
            for_children(ADMINISTRATORS, 0x1000_0000),
            allow(ADMINISTRATORS, FULL),
            allow(USERS, READ),
            for_children(USERS, 0xa000_0000),
        ],
    );
    drive.is_protected = false;
    drive
}

/// What `create_private_dir_new` makes.
fn private_folder() -> Access {
    access(
        USER,
        vec![allow(USER, FULL), for_children(USER, 0x1000_0000)],
    )
}

#[test]
fn the_daemons_check_of_a_picked_folder_has_the_same_limits() {
    assert_eq!(MAX_LOCATION_UNITS, 150);
    assert_eq!(
        crate::install_acl_policy::INSTALLED_OBJECT_WRITE_MASK,
        0x500d_0156
    );
    assert_eq!(
        crate::install_acl_policy::VOLUME_ROOT_WRITE_MASK,
        0x500c_0040
    );
    for owner in [
        USER,
        "S-1-5-18",
        "S-1-5-32-544",
        "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
    ] {
        assert_eq!(
            above(&access(owner, vec![]), USER, false),
            Ok(()),
            "{owner}"
        );
    }
}

#[test]
fn only_plain_folder_paths_on_a_drive_are_opened() {
    for path in [
        r"D:\Claude Manager Linux",
        r"D:\Claude Manager Linux (dev)",
        r"E:\資料\Claude Manager Linux",
        r"C:\Users\someone\VMs\Claude Manager Linux",
    ] {
        assert_eq!(root(path).as_deref(), Ok(path));
    }
    assert_eq!(
        root("d:/Data/Claude Manager Linux/").as_deref(),
        Ok(r"d:\Data\Claude Manager Linux")
    );
    for path in [
        "",
        r"D:\",
        r"D:",
        r"D:Claude Manager Linux",
        "Claude Manager Linux",
        r"\Claude Manager Linux",
        "/Volumes/T7/Claude Manager Linux",
        r"\\server\share\Claude Manager Linux",
        r"\\?\D:\Claude Manager Linux",
        r"\\.\D:\Claude Manager Linux",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Claude Manager Linux",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\Claude Manager Linux",
        r"D:\..\Claude Manager Linux",
        r"D:\Data\..\Claude Manager Linux",
        r"D:\.\Claude Manager Linux",
        r"D:\\Claude Manager Linux",
        r"D:\Claude Manager Linux.",
        r"D:\Claude Manager Linux ",
        r"D:\Data:stream\Claude Manager Linux",
        r"D:\Claude Manager Linux::$INDEX_ALLOCATION",
        r"D:\NUL\Claude Manager Linux",
        r"D:\PRN\Claude Manager Linux",
        r"D:\aux.txt\Claude Manager Linux",
        r"D:\CONIN$\Claude Manager Linux",
        r"D:\CONOUT$\Claude Manager Linux",
        r"D:\a<b\Claude Manager Linux",
        r"D:\a>b\Claude Manager Linux",
        "D:\\a\"b\\Claude Manager Linux",
        r"D:\a|b\Claude Manager Linux",
        r"D:\a?b\Claude Manager Linux",
        r"D:\a*b\Claude Manager Linux",
        r"1:\Claude Manager Linux",
        r"Dx\Claude Manager Linux",
        "D:\\Data\n\\Claude Manager Linux",
        "D:\\Data\0\\Claude Manager Linux",
    ] {
        assert_eq!(root(path), Err(Refusal::Path), "{path:?}");
    }
}

#[test]
fn a_location_leaves_room_for_its_files_names() {
    let longest = format!("D:\\{}", "文".repeat(147));
    assert_eq!(root(&longest).as_deref(), Ok(longest.as_str()));
    assert_eq!(root(&format!("{longest}a")), Err(Refusal::PathTooLong));
    // The longest names made there: a copy on its way in, and a seed being replaced.
    let id = uuid::Uuid::nil();
    for inside in [
        format!(".moving-{id}\\.cm-seed-{id}.partial"),
        format!("{id}\\.cm-seed-{id}.partial"),
        format!("{id}\\uefi-vars.fd.new"),
    ] {
        assert!(MAX_LOCATION_UNITS + 1 + inside.len() < 260, "{inside}");
    }
}

#[test]
fn only_a_local_fixed_drive_is_touched() {
    for target in [r"\Device\HarddiskVolume5", r"\Device\HarddiskVolume12"] {
        assert_eq!(drive_letter(target), Ok(()));
    }
    for alias in [
        r"\??\C:\Users\someone\Data",
        r"\??\D:\",
        r"\??\UNC\server\share",
        r"\??\Volume{01234567-89ab-cdef-0123-456789abcdef}\",
        r"\Device\HarddiskVolume5\Users\someone\Data",
        r"\Device\HarddiskVolume5\",
        r"\Device\HarddiskVolume",
        r"\Device\HarddiskVolumeShadowCopy1",
    ] {
        assert_eq!(drive_letter(alias), Err(Refusal::DriveAlias), "{alias}");
    }
    for other in [
        r"\Device\LanmanRedirector\;Z:0000000000012345\server\share",
        r"\Device\Mup\server\share",
        r"\Device\CdRom0",
        r"\Device\ImDisk0",
        "",
    ] {
        assert_eq!(drive_letter(other), Err(Refusal::NotFixedDrive), "{other}");
    }
    assert_eq!(fixed(3), Ok(()));
    // Unknown, no root, removable, network, CD, RAM disk.
    for kind in [0, 1, 2, 4, 5, 6] {
        assert_eq!(fixed(kind), Err(Refusal::NotFixedDrive), "{kind}");
        assert_eq!(
            volume(VOLUME, kind, 0x8),
            Err(Refusal::NotFixedDrive),
            "{kind}"
        );
    }
}

#[test]
fn the_open_drive_must_be_a_whole_volume_that_keeps_permissions() {
    assert_eq!(volume(VOLUME, 3, 0x03e7_2eff), Ok(()));
    assert_eq!(volume(VOLUME, 3, 0x8), Ok(()));
    // What exFAT and FAT32 report.
    for flags in [0, 0x0002_0006, 0x0000_0206] {
        assert_eq!(volume(VOLUME, 3, flags), Err(Refusal::NoPermissions));
    }
    // A letter that stands for a folder opens below a volume's root.
    for path in [
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Users\someone\Data",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}",
        r"\\?\UNC\server\share\",
        r"D:\",
        "",
    ] {
        assert_eq!(volume(path, 3, 0x8), Err(Refusal::DriveAlias), "{path}");
    }
}

#[test]
fn a_path_qemu_would_read_differently_is_refused() {
    for path in [
        r"\\?\Volume{0}\資料\Claude Manager Linux",
        r"\\?\Volume{0}\a,b",
    ] {
        assert_eq!(same_to_qemu(path, path), Ok(()));
    }
    // What Windows makes of characters the computer's code page lacks.
    for (path, read) in [
        (r"\\?\Volume{0}\Łukasz", r"\\?\Volume{0}\Lukasz"),
        (r"\\?\Volume{0}\資料", r"\\?\Volume{0}\??"),
        ("\\\\?\\Volume{0}\\a＂b", "\\\\?\\Volume{0}\\a\"b"),
        (r"\\?\Volume{0}\Data", r"\\?\Volume{0}\data"),
    ] {
        assert_eq!(
            same_to_qemu(path, read),
            Err(Refusal::NotInCodePage),
            "{path}"
        );
    }
}

#[test]
fn what_opened_must_be_directly_inside_the_folder_before_it() {
    let location = join(VOLUME, "Claude Manager Linux");
    assert_eq!(location, format!("{VOLUME}Claude Manager Linux"));
    assert_eq!(
        join(&location, "disk.img"),
        format!("{VOLUME}Claude Manager Linux\\disk.img")
    );
    assert_eq!(inside(VOLUME, "Claude Manager Linux", &location), Ok(()));
    assert_eq!(inside(VOLUME, "claude manager linux", &location), Ok(()));
    assert_eq!(
        inside(VOLUME, "DONNÉES", &format!("{VOLUME}Données")),
        Ok(())
    );
    for (name, opened) in [
        // A short name, a link elsewhere, a folder further down and another drive.
        ("CLAUDE~1", location.clone()),
        ("Claude Manager Linux", format!("{VOLUME}Other")),
        (
            "Claude Manager Linux",
            format!("{location}\\Claude Manager Linux"),
        ),
        (
            "Claude Manager Linux",
            format!("{VOLUME}Other\\Claude Manager Linux"),
        ),
        (
            "Claude Manager Linux",
            r"\\?\Volume{ffffffff-89ab-cdef-0123-456789abcdef}\Claude Manager Linux".to_owned(),
        ),
        (
            "Claude Manager Linux",
            r"D:\Claude Manager Linux".to_owned(),
        ),
        ("Claude Manager Linux", VOLUME.to_owned()),
        ("Claude Manager Linux", String::new()),
    ] {
        assert_eq!(
            inside(VOLUME, name, &opened),
            Err(Refusal::Elsewhere),
            "{opened}"
        );
    }
    // Folders whose names differ only in case are two folders where Windows is told so.
    let folder = format!("{VOLUME}Data");
    assert_eq!(
        inside(&folder, "disk.img", &format!("{VOLUME}data\\disk.img")),
        Err(Refusal::Elsewhere)
    );
}

#[test]
fn a_data_drives_own_permissions_are_accepted_only_on_its_root() {
    assert_eq!(above(&data_drive(), USER, true), Ok(()));
    // A folder a person makes there takes the same rights over, and others can rename it.
    let mut folder = access(
        USER,
        vec![
            allow(ADMINISTRATORS, FULL),
            allow(SYSTEM, FULL),
            allow(AUTHENTICATED_USERS, MODIFY),
            allow(USERS, READ),
        ],
    );
    folder.is_protected = false;
    assert_eq!(
        above(&folder, USER, false),
        Err(Refusal::ChangeableByOthers)
    );
}

#[test]
fn others_may_read_the_folders_above_but_not_change_or_replace_what_is_in_them() {
    let readable = |sid, mask| access(SYSTEM, vec![allow(SYSTEM, FULL), allow(sid, mask)]);
    for sid in [EVERYONE, AUTHENTICATED_USERS, USERS, NEIGHBOUR, OTHER_GUEST] {
        for is_drive in [true, false] {
            assert_eq!(above(&readable(sid, READ), USER, is_drive), Ok(()));
            // Delete children, change permissions, take ownership, and all rights at once.
            for mask in [0x40, 0x4_0000, 0x8_0000, 0x4000_0000, 0x1000_0000, FULL] {
                assert_eq!(
                    above(&readable(sid, mask), USER, is_drive),
                    Err(Refusal::ChangeableByOthers),
                    "{sid} {mask:#x} {is_drive}"
                );
            }
        }
        // Create files and folders, write attributes, delete: harmless only on a drive's root.
        for mask in [0x2, 0x4, 0x10, 0x100, 0x1_0000] {
            assert_eq!(above(&readable(sid, mask), USER, true), Ok(()));
            assert_eq!(
                above(&readable(sid, mask), USER, false),
                Err(Refusal::ChangeableByOthers),
                "{sid} {mask:#x}"
            );
        }
    }
    for sid in [USER, SYSTEM, ADMINISTRATORS, TRUSTED_INSTALLER] {
        assert_eq!(above(&readable(sid, FULL), USER, false), Ok(()));
    }
}

#[test]
fn the_folders_above_are_judged_by_what_counts_for_themselves() {
    let folder = access(
        USER,
        vec![
            Entry::Deny,
            for_children(EVERYONE, FULL),
            for_children("S-1-3-0", 0x1000_0000),
        ],
    );
    assert_eq!(above(&folder, USER, false), Ok(()));
    let unknown = access(USER, vec![allow(USER, FULL), Entry::Other]);
    assert_eq!(
        above(&unknown, USER, false),
        Err(Refusal::UnsupportedPermissions)
    );
    let open = Access {
        entries: None,
        ..access(USER, vec![])
    };
    for is_drive in [true, false] {
        assert_eq!(
            above(&open, USER, is_drive),
            Err(Refusal::ChangeableByOthers)
        );
    }
}

#[test]
fn the_folders_above_belong_to_the_person_or_windows() {
    for owner in [NEIGHBOUR, USERS, EVERYONE, GUEST, ""] {
        for is_drive in [true, false] {
            assert_eq!(
                above(&access(owner, vec![]), USER, is_drive),
                Err(Refusal::ForeignOwner),
                "{owner}"
            );
        }
    }
}

#[test]
fn nobody_else_may_even_read_an_accounts_disk() {
    let with = |entry| {
        let mut folder = private_folder();
        folder.entries.as_mut().unwrap().push(entry);
        folder
    };
    assert_eq!(private(&private_folder(), USER, None, Kind::Folder), Ok(()));
    for sid in [SYSTEM, ADMINISTRATORS] {
        assert_eq!(
            private(&with(allow(sid, FULL)), USER, None, Kind::Folder),
            Ok(())
        );
    }
    // Every group QEMU of another account still has, other people and other accounts.
    for sid in [
        EVERYONE,
        AUTHENTICATED_USERS,
        USERS,
        NEIGHBOUR,
        OTHER_GUEST,
        TRUSTED_INSTALLER,
        "S-1-3-0",
        "S-1-15-2-1",
    ] {
        for entry in [allow(sid, 0x1), allow(sid, READ), for_children(sid, READ)] {
            for kind in [Kind::Folder, Kind::File] {
                assert_eq!(
                    private(&with(entry.clone()), USER, Some(GUEST), kind),
                    Err(Refusal::OpenToOthers),
                    "{entry:?}"
                );
            }
        }
    }
    assert_eq!(
        private(&with(Entry::Other), USER, Some(GUEST), Kind::File),
        Err(Refusal::UnsupportedPermissions)
    );
    let open = Access {
        entries: None,
        ..private_folder()
    };
    assert_eq!(
        private(&open, USER, Some(GUEST), Kind::Folder),
        Err(Refusal::OpenToOthers)
    );
}

#[test]
fn an_accounts_linux_is_let_into_its_own_folder_only() {
    let mut folder = private_folder();
    folder.entries.as_mut().unwrap().push(allow(GUEST, READ));
    assert_eq!(private(&folder, USER, Some(GUEST), Kind::Folder), Ok(()));
    // The location's folder holds every account's, and lets none of them in.
    assert_eq!(
        private(&folder, USER, None, Kind::Folder),
        Err(Refusal::OpenToOthers)
    );
    assert_eq!(
        private(&folder, USER, Some(OTHER_GUEST), Kind::Folder),
        Err(Refusal::OpenToOthers)
    );
}

#[test]
fn an_accounts_disk_belongs_to_the_person_who_asks() {
    for owner in [NEIGHBOUR, SYSTEM, ADMINISTRATORS, GUEST] {
        let foreign = Access {
            owner: owner.to_owned(),
            ..private_folder()
        };
        for kind in [Kind::Folder, Kind::File] {
            assert_eq!(
                private(&foreign, USER, Some(GUEST), kind),
                Err(Refusal::ForeignOwner),
                "{owner}"
            );
        }
    }
}

#[test]
fn only_folders_must_be_cut_off_from_the_folder_above() {
    let inheriting = Access {
        is_protected: false,
        ..private_folder()
    };
    assert_eq!(
        private(&inheriting, USER, None, Kind::Folder),
        Err(Refusal::Inherits)
    );
    // Files the daemon makes take their entries from the account's private folder.
    assert_eq!(private(&inheriting, USER, None, Kind::File), Ok(()));
}

#[test]
fn an_account_ends_up_with_exactly_the_access_it_was_given() {
    let with = |entries: &[Entry]| {
        let mut file = private_folder();
        file.entries.as_mut().unwrap().extend_from_slice(entries);
        file
    };
    let check = |entries: &[Entry]| granted(&with(entries), USER, GUEST, READ, Kind::Folder);
    assert_eq!(check(&[allow(GUEST, READ)]), Ok(()));
    for entries in [
        vec![],
        vec![allow(GUEST, READ_WRITE)],
        vec![allow(GUEST, FULL)],
        vec![allow(GUEST, READ), allow(GUEST, FULL)],
        vec![for_children(GUEST, READ)],
        vec![allow(GUEST, READ), for_children(GUEST, FULL)],
        vec![allow(GUEST, READ), allow(NEIGHBOUR, READ)],
    ] {
        assert_eq!(check(&entries), Err(Refusal::OpenToOthers), "{entries:?}");
    }
}

#[test]
fn every_refusal_reaches_the_daemon_by_a_public_code_without_private_details() {
    let mut rejection = StartupRejection::default();
    rejection.accept_linux();
    let code = |error: io::Error| {
        let error = Err::<(), _>(error)
            .at("open Linux disk location")
            .at("prepare Linux storage")
            .at("spawn Linux guest")
            .unwrap_err();
        rejection.code(&error)
    };
    for refusal in [
        Refusal::Path,
        Refusal::PathTooLong,
        Refusal::NotInCodePage,
        Refusal::DriveAlias,
        Refusal::NotFixedDrive,
        Refusal::NoPermissions,
        Refusal::NotPlain,
        Refusal::Elsewhere,
        Refusal::ForeignOwner,
        Refusal::Inherits,
        Refusal::ChangeableByOthers,
        Refusal::OpenToOthers,
        Refusal::UnsupportedPermissions,
        Refusal::Empty,
    ] {
        let error = judged::<()>(Err(refusal)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        let text = error.to_string();
        assert!(text.ends_with(&refusal.to_string()));
        assert!(!text.contains("S-1-") && !text.contains('\\'), "{text}");
        // Characters are the one refusal that says nothing about who can reach the disk.
        let expected = match refusal {
            Refusal::NotInCodePage => "linux_storage_characters",
            _ => "linux_storage_location",
        };
        assert_eq!(code(error), Some(expected), "{refusal:?}");
    }
    // An unplugged drive or a missing file is not a refusal.
    assert_eq!(code(io::Error::from_raw_os_error(3)), Some("linux_storage"));
    assert_eq!(judged(Ok(7)).unwrap(), 7);
}

#[test]
fn a_sign_in_that_may_read_no_drive_letter_has_a_public_code_of_its_own() {
    let mut rejection = StartupRejection::default();
    rejection.accept_linux();
    let answer = |given: Result<&str, i32>| {
        given
            .map(str::to_owned)
            .map_err(io::Error::from_raw_os_error)
    };
    let code = |letter, system_drive| {
        let error = letter_target(answer(letter), || answer(system_drive))
            .at("open drive of disk location")
            .at("prepare Linux storage")
            .at("spawn Linux guest")
            .unwrap_err();
        rejection.code(&error)
    };
    let volume = r"\Device\HarddiskVolume3";
    assert_eq!(code(Err(5), Err(5)), Some("linux_storage_drives"));
    // One letter alone is refused, the system drive fails otherwise, a letter stands for nothing.
    for (letter, system_drive) in [(5, Ok(volume)), (5, Err(2)), (2, Err(5))] {
        assert_eq!(code(Err(letter), system_drive), Some("linux_storage"));
    }
    let found = letter_target(answer(Ok(volume)), || answer(Err(5)));
    assert_eq!(found.unwrap(), volume);
}
