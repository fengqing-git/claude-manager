use super::*;

const ME: &str = "S-1-5-21-1-2-3-1001";
const EVERYONE: &str = "S-1-1-0";
const AUTHENTICATED_USERS: &str = "S-1-5-11";
const USERS: &str = "S-1-5-32-545";
const FULL: u32 = 0x001f_01ff;
const MODIFY: u32 = 0x0013_01bf;
const READ: u32 = 0x0012_00a9;

fn fixed() -> Drive {
    Drive {
        device: r"\Device\HarddiskVolume3".to_owned(),
        kind: DRIVE_FIXED,
        file_system: "NTFS".to_owned(),
        flags: 0x03e7_2eff,
        available_bytes: 1 << 40,
        is_hidden: false,
    }
}

fn code<T>(result: Result<T, DiskFolderRefusal>) -> &'static str {
    result.map_or_else(|refusal| refusal.code(), |_| "accepted")
}

fn allow(sid: &str, mask: u32) -> Entry {
    Entry {
        kind: ACCESS_ALLOWED,
        flags: 0,
        mask,
        sid: sid.to_owned(),
    }
}

fn handed_down(entry: Entry) -> Entry {
    Entry {
        flags: INHERIT_ONLY | 0x3,
        ..entry
    }
}

#[test]
fn only_a_fixed_disk_that_keeps_permissions_and_sparse_files_will_do() {
    let with = |change: fn(&mut Drive)| {
        let mut drive = fixed();
        change(&mut drive);
        judge(r"D:\", &drive)
    };
    assert_eq!(code(judge(r"D:\", &fixed())), "accepted");
    assert_eq!(
        code(with(|drive| drive.file_system = "ReFS".to_owned())),
        "accepted"
    );
    for (change, expected) in [
        (
            (|drive: &mut Drive| drive.kind = 0) as fn(&mut Drive),
            "disk_missing",
        ),
        (|drive| drive.kind = 1, "disk_missing"),
        (|drive| drive.device = String::new(), "disk_missing"),
        // Nothing is known of it then, and it is not called missing.
        (
            |drive| {
                *drive = Drive {
                    is_hidden: true,
                    ..Drive::default()
                };
            },
            "drives_hidden",
        ),
        (|drive| drive.kind = 2, "removable"),
        (|drive| drive.kind = 4, "network"),
        (|drive| drive.kind = 5, "unsupported_drive"),
        (|drive| drive.kind = 6, "unsupported_drive"),
        // Made by a program that keeps its own disks in files.
        (
            |drive| drive.device = r"\Device\VeraCryptVolumeE".to_owned(),
            "unsupported_drive",
        ),
        (
            |drive| drive.device = r"\??\C:\Users\someone\folder".to_owned(),
            "drive_alias",
        ),
        (|drive| drive.device.push_str(r"\folder"), "drive_alias"),
        (|drive| drive.device.truncate(VOLUME.len()), "drive_alias"),
        (|drive| drive.flags &= !0x40, "file_system"),
        (|drive| drive.flags |= 0x8_0000, "read_only"),
    ] {
        let refused = with(change).unwrap_err();
        assert_eq!(refused.code(), expected);
        assert_eq!(refused.path().to_str(), Some(r"D:\"));
    }
    // The flags Windows reports for them: neither has permissions or sparse files.
    for (name, flags) in [("exFAT", 0x0202_0006), ("FAT32", 0x0002_0006)] {
        let drive = Drive {
            file_system: name.to_owned(),
            flags,
            ..fixed()
        };
        let refused = judge(r"E:\", &drive).unwrap_err();
        assert!(
            matches!(&refused, DiskFolderRefusal::FileSystem { file_system, .. } if file_system == name),
            "{refused:?}"
        );
    }
}

#[test]
fn letters_are_hidden_only_when_the_system_drive_is_refused_too() {
    let hidden = |code, system_drive: Result<&str, i32>| {
        are_letters_hidden(&io::Error::from_raw_os_error(code), || {
            system_drive
                .map(str::to_owned)
                .map_err(io::Error::from_raw_os_error)
        })
    };
    let volume = r"\Device\HarddiskVolume3";
    assert!(hidden(5, Err(5)));
    // One letter alone is refused, the system drive fails otherwise, a letter stands for nothing.
    for (code, system_drive) in [(5, Ok(volume)), (5, Err(2)), (2, Err(5))] {
        assert!(!hidden(code, system_drive), "{code} {system_drive:?}");
    }
}

#[test]
fn an_unknown_encryption_state_is_no_answer() {
    let answers = (0..=9).map(is_encrypted).collect::<Vec<_>>();
    let (yes, no) = (Some(true), Some(false));
    assert_eq!(answers, [None, yes, no, yes, no, yes, yes, no, no, None]);
}

#[test]
fn only_a_whole_volume_is_a_drive_root() {
    assert!(is_volume_root(
        r"\\?\Volume{01234567-89ab-cdef-0123-456789ABCDEF}\"
    ));
    for path in [
        r"\\?\D:\",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\folder",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\\",
        r"\\?\Volume{0123456789abcdef0123456789abcdef}\",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdeg}\",
        r"\\?\Volume{}\",
    ] {
        assert!(!is_volume_root(path), "{path}");
    }
}

#[test]
fn the_roots_windows_makes_are_safe_and_an_open_one_is_not() {
    let system_drive = [
        handed_down(allow(AUTHENTICATED_USERS, 0xe001_0000)),
        allow(AUTHENTICATED_USERS, 0x4),
        allow(SYSTEM, FULL),
        allow(ADMINISTRATORS, FULL),
        allow(USERS, READ),
    ];
    assert!(is_safe(TRUSTED_INSTALLER, Some(&system_drive), ME, true));
    let data_drive = [
        handed_down(allow(AUTHENTICATED_USERS, 0xe001_0000)),
        allow(AUTHENTICATED_USERS, MODIFY),
        allow(SYSTEM, FULL),
        allow(ADMINISTRATORS, FULL),
        allow(USERS, READ),
    ];
    assert!(is_safe(SYSTEM, Some(&data_drive), ME, true));
    // A folder made on that drive takes over what its root hands down.
    assert!(!is_safe(ME, Some(&data_drive), ME, false));
    // As many portable disks come formatted.
    assert!(!is_safe(
        ADMINISTRATORS,
        Some(&[allow(EVERYONE, FULL)]),
        ME,
        true
    ));
}

#[test]
fn whoever_can_change_a_folder_above_makes_it_unsafe() {
    let only_mine = [allow(ME, FULL), allow(SYSTEM, FULL)];
    assert!(is_safe(ME, Some(&only_mine), ME, false));
    assert!(is_safe(ME, Some(&[]), ME, false));
    assert!(!is_safe(ME, None, ME, false), "no list at all");
    for stranger in ["S-1-5-21-1-2-3-1002", "S-1-5-21-9-9-9-1001", USERS] {
        assert!(!is_safe(stranger, Some(&only_mine), ME, false));
        assert!(!is_safe(stranger, Some(&only_mine), ME, true));
    }
    // Adding files or folders, changing attributes, deleting it or what is in it, changing
    // its permissions or its owner, and the generic rights that hold these.
    for right in [
        0x2,
        0x4,
        0x10,
        0x40,
        0x100,
        0x1_0000,
        0x4_0000,
        0x8_0000,
        0x1000_0000,
        0x4000_0000,
    ] {
        let entries = [allow(ME, FULL), allow(USERS, READ | right)];
        assert!(!is_safe(ME, Some(&entries), ME, false), "{right:#x}");
        let is_harmless_on_a_root = matches!(right, 0x2 | 0x4 | 0x10 | 0x100 | 0x1_0000);
        assert_eq!(
            is_safe(ME, Some(&entries), ME, true),
            is_harmless_on_a_root,
            "{right:#x}"
        );
    }
    assert!(is_safe(ME, Some(&[allow(EVERYONE, READ)]), ME, false));
}

#[test]
fn denials_and_what_is_only_handed_down_do_no_harm_but_unknown_entries_do() {
    let of_kind = |kind| Entry {
        kind,
        ..allow(EVERYONE, FULL)
    };
    assert!(is_safe(ME, Some(&[of_kind(ACCESS_DENIED)]), ME, false));
    assert!(is_safe(
        ME,
        Some(&[handed_down(allow(EVERYONE, FULL))]),
        ME,
        false
    ));
    for kind in [2, 5, 9, 11] {
        for entry in [of_kind(kind), handed_down(of_kind(kind))] {
            assert!(!is_safe(ME, Some(&[entry]), ME, false), "{kind}");
        }
    }
}

/// The account service checks with the same numbers: a change here has to happen there too.
#[test]
fn the_numbers_shared_with_the_account_service_stay() {
    assert_eq!(FOLDER_WRITE_MASK, 0x500d_0156);
    assert_eq!(DRIVE_WRITE_MASK, 0x500c_0040);
    for owner in [ME, SYSTEM, ADMINISTRATORS, TRUSTED_INSTALLER] {
        assert!(is_safe(owner, Some(&[]), ME, false));
    }
    assert_eq!(
        [SYSTEM, ADMINISTRATORS, TRUSTED_INSTALLER],
        [
            "S-1-5-18",
            "S-1-5-32-544",
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
        ]
    );
}

#[test]
fn only_other_people_count_as_someone_else() {
    for (profile, is_other) in [
        (ME, false),
        ("S-1-5-21-1-2-3-1001.bak", false),
        ("S-1-5-21-1-2-3-1002", true),
        ("S-1-5-21-1-2-3-1002.bak", true),
        // Of a domain, and of a company in Microsoft's cloud.
        ("S-1-5-21-7-8-9-1001", true),
        ("S-1-12-1-1-2-3-4", true),
        // The administrator Windows comes with, the system and services.
        ("S-1-5-21-1-2-3-500", false),
        (SYSTEM, false),
        ("S-1-5-19", false),
        (TRUSTED_INSTALLER, false),
        (PEOPLE, false),
        ("", false),
    ] {
        assert_eq!(is_someone_else(profile, ME), is_other, "{profile}");
    }
    assert!(!is_someone_else("S-1-12-1-1-2-3-4", "S-1-12-1-1-2-3-4"));
}
