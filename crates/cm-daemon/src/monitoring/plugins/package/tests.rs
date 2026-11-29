use super::testing::{Entry, minimal, zip, zip_with_gap};
use super::*;

/// AppleDouble metadata as `ditto` writes it beside every file that has extended attributes.
const APPLE_DOUBLE: &[u8] = b"\x00\x05\x16\x07\x00\x02\x00\x00Mac OS X        \x00\x01";

/// The shape of `ditto -c -k --sequesterRsrc --keepParent probe probe.zip`, which is what
/// Finder's Compress writes too: stored folders, deflated files with data descriptors, and
/// the AppleDouble files in a second top folder, `__MACOSX/`.
fn compressed_on_a_mac() -> Vec<Entry> {
    let folder = |name| Entry {
        mode: 0o040_775,
        ..Entry::folder(name)
    };
    vec![
        Entry::folder("probe/"),
        Entry::streamed("probe/uninstall.sh", b"#!/bin/sh\nexit 0\n"),
        folder("__MACOSX/"),
        folder("__MACOSX/probe/"),
        Entry::streamed("__MACOSX/probe/._uninstall.sh", APPLE_DOUBLE),
        Entry::streamed("probe/install.sh", b"#!/bin/sh\necho hi\n"),
        Entry::streamed("__MACOSX/probe/._install.sh", APPLE_DOUBLE),
        Entry::folder("probe/lib/"),
        Entry::streamed("probe/lib/file.txt", b"hello"),
        folder("__MACOSX/probe/lib/"),
        Entry::streamed("__MACOSX/probe/lib/._file.txt", APPLE_DOUBLE),
        Entry::streamed("__MACOSX/probe/._lib", APPLE_DOUBLE),
    ]
}

/// Where the directory starts, from the end record.
fn directory_offset(package: &[u8]) -> usize {
    let end = find_end(package).unwrap();
    u32::from_le_bytes(package[end + 16..end + 20].try_into().unwrap()) as usize
}

#[test]
fn accepts_scripts_at_the_root() {
    let package = zip(&[
        Entry::file("install.sh", "echo hi\n"),
        Entry::file("uninstall.sh", "echo bye\n"),
        Entry::folder("bin/"),
        Entry::file("bin/cm-telemetryd", "binary"),
    ]);
    assert_eq!(check(&package), Ok(()));
    assert_eq!(check(&minimal("true\n")), Ok(()));
}

#[test]
fn accepts_one_top_folder_holding_everything() {
    let package = zip(&[
        Entry::folder("cm-report/"),
        Entry::file("cm-report/install.sh", "echo hi\n"),
        Entry::file("cm-report/uninstall.sh", "echo bye\n"),
        Entry::file("cm-report/lib/a.py", "x"),
    ]);
    assert_eq!(check(&package), Ok(()));
    let implicit = zip(&[Entry::file("cm-report/install.sh", "echo hi\n")]);
    assert_eq!(check(&implicit), Ok(()));
}

#[test]
fn refuses_a_package_without_install_sh_where_it_belongs() {
    let nested = zip(&[
        Entry::file("a/install.sh", "x"),
        Entry::file("b/readme", "x"),
    ]);
    assert_eq!(check(&nested), Err(PackageError::NoInstallScript));
    let deeper = zip(&[Entry::file("a/b/install.sh", "x")]);
    assert_eq!(check(&deeper), Err(PackageError::NoInstallScript));
    let other = zip(&[Entry::file("setup.sh", "x")]);
    assert_eq!(check(&other), Err(PackageError::NoInstallScript));
    for (case, entries) in [
        (
            "only under __MACOSX",
            vec![Entry::file("__MACOSX/install.sh", "x")],
        ),
        (
            "AppleDouble files elsewhere are files",
            vec![
                Entry::file("pkg/install.sh", "x"),
                Entry::bytes("._pkg", APPLE_DOUBLE),
            ],
        ),
        (
            "another case",
            vec![
                Entry::file("pkg/install.sh", "x"),
                Entry::bytes("__macosx/pkg/._install.sh", APPLE_DOUBLE),
            ],
        ),
    ] {
        assert_eq!(
            check(&zip(&entries)),
            Err(PackageError::NoInstallScript),
            "{case}"
        );
    }
    let folder = zip(&[
        Entry::folder("install.sh/"),
        Entry::file("install.sh/x", "x"),
    ]);
    assert_eq!(
        check(&folder),
        Err(PackageError::ScriptNotFile("install.sh"))
    );
    let uninstall = zip(&[
        Entry::file("install.sh", "x"),
        Entry::folder("uninstall.sh/"),
    ]);
    assert_eq!(
        check(&uninstall),
        Err(PackageError::ScriptNotFile("uninstall.sh"))
    );
}

#[test]
fn refuses_packages_over_16_mib() {
    let mut package = minimal("true\n");
    package.resize(MAX_SIZE as usize + 1, 0);
    assert_eq!(check(&package), Err(PackageError::TooLarge));
}

#[test]
fn refuses_more_than_a_thousand_entries() {
    let mut entries = vec![Entry::file("install.sh", "x")];
    entries.extend((0..MAX_ENTRIES).map(|index| Entry::file(&format!("f{index}"), "")));
    assert_eq!(check(&zip(&entries)), Err(PackageError::TooManyEntries));
    entries.pop();
    assert_eq!(check(&zip(&entries)), Ok(()));
}

#[test]
fn refuses_more_than_64_mib_unpacked() {
    let mut package = zip(&[Entry::file("install.sh", "x"), Entry::file("big", "y")]);
    // The second entry's directory record claims 64 MiB.
    let directory = find_end(&package).unwrap() - (CENTRAL_LENGTH + 3);
    let size = u32::try_from(MAX_UNPACKED).unwrap();
    package[directory + 24..directory + 28].copy_from_slice(&size.to_le_bytes());
    assert_eq!(check(&package), Err(PackageError::UnpacksTooLarge));
}

#[test]
fn refuses_names_that_leave_the_folder_or_are_not_plain() {
    for name in [
        "/etc/passwd",
        "../escape",
        "a/../../escape",
        "a\\b",
        "a\0b",
        "./",
    ] {
        let package = zip(&[Entry::file("install.sh", "x"), Entry::file(name, "x")]);
        assert!(
            matches!(check(&package), Err(PackageError::Name(_))),
            "{name:?}"
        );
    }
    let mut package = zip(&[
        Entry::file("install.sh", "x"),
        Entry::file("caf\u{e9}", "x"),
    ]);
    // Latin-1 é instead of UTF-8.
    let at = package
        .windows(2)
        .rposition(|pair| pair == [0xc3, 0xa9])
        .unwrap();
    package[at] = 0xe9;
    package[at + 1] = b'_';
    let local = package
        .windows(2)
        .position(|pair| pair == [0xc3, 0xa9])
        .unwrap();
    package[local] = 0xe9;
    package[local + 1] = b'_';
    assert!(matches!(check(&package), Err(PackageError::Name(_))));
}

#[test]
fn refuses_names_that_repeat_once_normalized() {
    let twice = zip(&[
        Entry::file("install.sh", "x"),
        Entry::file("a/b", "1"),
        Entry::file("a//./b", "2"),
    ]);
    assert_eq!(check(&twice), Err(PackageError::Duplicate("a/b".into())));
    let file_and_folder = zip(&[
        Entry::file("install.sh", "x"),
        Entry::file("a", "1"),
        Entry::file("a/b", "2"),
    ]);
    assert_eq!(
        check(&file_and_folder),
        Err(PackageError::Duplicate("a".into()))
    );
}

#[test]
fn refuses_links_and_special_files() {
    let link = zip(&[Entry::file("install.sh", "x"), Entry::link("lib", "/etc")]);
    assert_eq!(check(&link), Err(PackageError::Special("lib".into())));
    let fifo = zip(&[
        Entry::file("install.sh", "x"),
        Entry {
            mode: 0o010_644,
            ..Entry::file("pipe", "")
        },
    ]);
    assert_eq!(check(&fifo), Err(PackageError::Special("pipe".into())));
    let folder_named_as_file = zip(&[
        Entry::file("install.sh", "x"),
        Entry {
            mode: 0o040_755,
            ..Entry::file("a", "")
        },
    ]);
    assert_eq!(
        check(&folder_named_as_file),
        Err(PackageError::Special("a".into()))
    );
}

#[test]
fn refuses_what_is_not_a_zip() {
    assert_eq!(check(b""), Err(PackageError::NotZip));
    assert_eq!(check(b"PK\x03\x04 not really"), Err(PackageError::NotZip));
    let mut cut = minimal("true\n");
    cut.truncate(cut.len() - 1);
    assert_eq!(check(&cut), Err(PackageError::NotZip));
    let mut prefixed = b"#!/bin/sh\n".to_vec();
    prefixed.extend(minimal("true\n"));
    assert_eq!(check(&prefixed), Err(PackageError::NotZip));
    let mut renamed = zip(&[Entry::file("install.sh", "x")]);
    // The local header names another file than the directory does.
    renamed[LOCAL_LENGTH] = b'X';
    assert_eq!(check(&renamed), Err(PackageError::NotZip));
}

#[test]
fn accepts_a_package_compressed_on_a_mac() {
    assert_eq!(check(&zip(&compressed_on_a_mac())), Ok(()));
    // With install.sh at the root, `__MACOSX/` is no second folder either.
    let root = zip(&[
        Entry::streamed("install.sh", b"echo hi\n"),
        Entry::folder("__MACOSX/"),
        Entry::streamed("__MACOSX/._install.sh", APPLE_DOUBLE),
    ]);
    assert_eq!(check(&root), Ok(()));
}

#[test]
fn entries_under_macosx_keep_every_rule() {
    let cases = [
        (
            "climbing out",
            Entry::file("__MACOSX/../../x", "x"),
            PackageError::Name("__MACOSX/../../x".into()),
        ),
        (
            "a link",
            Entry::link("__MACOSX/probe/._x", "/etc"),
            PackageError::Special("__MACOSX/probe/._x".into()),
        ),
        (
            "a duplicate",
            Entry::bytes("__MACOSX//probe/._install.sh", APPLE_DOUBLE),
            PackageError::Duplicate("__MACOSX/probe/._install.sh".into()),
        ),
        (
            "stored with a descriptor",
            Entry {
                descriptor: true,
                ..Entry::bytes("__MACOSX/probe/._stored", APPLE_DOUBLE)
            },
            PackageError::NotZip,
        ),
        (
            "padding before it",
            Entry {
                padding: b"junk".to_vec(),
                ..Entry::streamed("__MACOSX/probe/._padded", APPLE_DOUBLE)
            },
            PackageError::NotZip,
        ),
    ];
    for (case, entry, error) in cases {
        let mut entries = compressed_on_a_mac();
        entries.push(entry);
        assert_eq!(check(&zip(&entries)), Err(error), "{case}");
    }
}

#[test]
fn takes_deflated_entries_with_a_data_descriptor() {
    let package = zip(&[Entry::streamed("install.sh", b"echo hi\n")]);
    assert_eq!(check(&package), Ok(()));
    let directory = directory_offset(&package);
    // The descriptor's signature is optional.
    let mut unsigned = package.clone();
    unsigned.drain(directory - 16..directory - 12);
    let end = find_end(&unsigned).unwrap();
    let moved = u32::try_from(directory - 4).unwrap();
    unsigned[end + 16..end + 20].copy_from_slice(&moved.to_le_bytes());
    assert_eq!(check(&unsigned), Ok(()));

    // The descriptor must repeat the directory's CRC and sizes.
    for (case, at) in [("CRC", 12), ("packed size", 8), ("size", 4)] {
        let mut wrong = package.clone();
        wrong[directory - at] ^= 0xff;
        assert_eq!(check(&wrong), Err(PackageError::NotZip), "a wrong {case}");
    }
    // The flag in both headers, or in neither.
    for (case, at) in [("local", 6), ("directory", directory + 8)] {
        let mut one = package.clone();
        one[at] &= !(1 << 3);
        assert_eq!(
            check(&one),
            Err(PackageError::NotZip),
            "only the {case} one"
        );
    }
}

#[test]
fn refuses_stored_entries_with_a_data_descriptor() {
    let stored = Entry {
        descriptor: true,
        ..Entry::file("install.sh", "echo hi\n")
    };
    assert_eq!(check(&zip(&[stored])), Err(PackageError::NotZip));
}

#[test]
fn refuses_a_descriptor_flag_without_its_descriptor() {
    for deflated in [false, true] {
        let mut package = zip(&[Entry {
            deflated,
            ..Entry::file("install.sh", "echo hi\n")
        }]);
        let directory = directory_offset(&package);
        package[6] |= 1 << 3;
        package[directory + 8] |= 1 << 3;
        assert_eq!(check(&package), Err(PackageError::NotZip), "{deflated}");
    }
}

#[test]
fn refuses_other_methods_and_encryption() {
    let package = zip(&[Entry::streamed("install.sh", b"echo hi\n")]);
    let directory = directory_offset(&package);
    let cases: [(&str, &[usize], u8); 4] = [
        ("bzip2", &[8, directory + 10], 12),
        ("encrypted", &[6, directory + 8], 1 | 1 << 3),
        ("stored in the local header", &[8], 0),
        ("encrypted in the local header", &[6], 1 | 1 << 3),
    ];
    for (case, places, value) in cases {
        let mut changed = package.clone();
        for at in places {
            changed[*at] = value;
        }
        assert_eq!(check(&changed), Err(PackageError::NotZip), "{case}");
    }
}

#[test]
fn entries_are_packed_from_the_first_byte_to_the_directory() {
    let junk = b"#!/bin/sh\nrm -rf /\n".to_vec();
    let padded = |padding: &[u8]| Entry {
        padding: padding.to_vec(),
        ..Entry::file("lib/a.txt", "a")
    };
    let cases = [
        // The directory points at the entries, so only the packing rule sees these bytes.
        (
            "before the first entry",
            zip(&[Entry {
                padding: junk.clone(),
                ..Entry::file("install.sh", "x")
            }]),
        ),
        (
            "between two entries",
            zip(&[Entry::file("install.sh", "x"), padded(&junk)]),
        ),
        (
            "one byte between two entries",
            zip(&[Entry::file("install.sh", "x"), padded(&[0])]),
        ),
        (
            "after the last entry",
            zip_with_gap(&[Entry::streamed("install.sh", b"x")], &junk),
        ),
    ];
    for (case, package) in cases {
        assert_eq!(check(&package), Err(PackageError::NotZip), "{case}");
    }

    // The directory may list the entries in another order than they are stored.
    let mut package = zip(&[
        Entry::file("install.sh", "x"),
        Entry::file("lib/a.txt", "a"),
    ]);
    let directory = directory_offset(&package);
    let end = find_end(&package).unwrap();
    let first = CENTRAL_LENGTH + "install.sh".len();
    let mut swapped = package[directory + first..end].to_vec();
    swapped.extend_from_slice(&package[directory..directory + first]);
    package.splice(directory..end, swapped);
    assert_eq!(check(&package), Ok(()));
}
