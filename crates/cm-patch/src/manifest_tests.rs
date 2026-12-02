use super::*;

fn dir(path: &str) -> Entry {
    Entry {
        path: path.into(),
        kind: Kind::Dir,
        mode: Some(0o755),
        size: None,
        sha256: None,
        target: None,
        source: None,
        blob: None,
    }
}

fn file(path: &str, source: Source, blob: Option<&str>) -> Entry {
    Entry {
        path: path.into(),
        kind: Kind::File,
        mode: Some(0o644),
        size: Some(3),
        sha256: Some("ab".repeat(32)),
        target: None,
        source: Some(source),
        blob: blob.map(str::to_owned),
    }
}

fn link(path: &str, target: &str) -> Entry {
    Entry {
        path: path.into(),
        kind: Kind::Symlink,
        mode: None,
        size: None,
        sha256: None,
        target: Some(target.into()),
        source: None,
        blob: None,
    }
}

fn manifest(entries: Vec<Entry>) -> Manifest {
    Manifest {
        v: FORMAT,
        platform: "macos-arm64".into(),
        from: "0.1.0".into(),
        to: "0.2.0".into(),
        entries,
        removed: Vec::new(),
    }
}

fn good() -> Vec<Entry> {
    vec![
        dir("Contents"),
        file("Contents/Info.plist", Source::Patch, Some("blobs/0.zst")),
        dir("Contents/MacOS"),
        file("Contents/MacOS/app", Source::Unchanged, None),
        file("Contents/MacOS/new", Source::Full, Some("blobs/1.zst")),
        link("Contents/MacOS/old", "app"),
    ]
}

#[test]
fn accepts_a_whole_bundle_and_numbers_the_blobs() {
    let plan = manifest(good()).check().unwrap();
    assert_eq!(plan.header.from, "0.1.0");
    assert_eq!(plan.items.len(), 6);
    assert!(matches!(
        &plan.items[1],
        Item::File { content: Content::Patch(blob), .. } if blob == "blobs/0.zst"
    ));
    assert!(matches!(
        &plan.items[4],
        Item::File { content: Content::Full(blob), .. } if blob == "blobs/1.zst"
    ));
    let bytes = serde_json::to_vec(&manifest(good())).unwrap();
    assert_eq!(Manifest::parse(&bytes).unwrap(), plan);
}

#[test]
fn refuses_paths_that_leave_the_bundle() {
    for path in [
        "/etc/passwd",
        "../outside",
        "Contents/../../outside",
        "Contents//x",
    ] {
        let mut entries = good();
        entries.push(file(path, Source::Unchanged, None));
        assert!(
            matches!(
                manifest(entries).check(),
                Err(ManifestError::Path { .. } | ManifestError::Order(_))
            ),
            "{path}"
        );
    }
}

#[test]
fn refuses_links_that_escape() {
    for target in [
        "/usr/bin/true",
        "../../../x",
        "x/../../..",
        "../../../Contents",
    ] {
        let mut entries = good();
        entries[5] = link("Contents/MacOS/old", target);
        assert!(
            matches!(manifest(entries).check(), Err(ManifestError::Target { .. })),
            "{target}"
        );
    }
}

#[test]
fn nothing_is_written_through_a_link() {
    let mut entries = good();
    entries.push(link("Contents/Z", "MacOS"));
    entries.push(file("Contents/Z/x", Source::Unchanged, None));
    assert_eq!(
        manifest(entries).check(),
        Err(ManifestError::Order("Contents/Z/x".into()))
    );
}

#[test]
fn refuses_duplicates_even_in_another_case() {
    let mut entries = good();
    entries.insert(3, file("Contents/MacOS/app", Source::Unchanged, None));
    assert!(matches!(
        manifest(entries).check(),
        Err(ManifestError::Duplicate(_))
    ));
    let mut entries = good();
    entries.insert(3, file("Contents/MacOS/APP", Source::Unchanged, None));
    assert!(matches!(
        manifest(entries).check(),
        Err(ManifestError::Duplicate(_))
    ));
}

#[test]
fn refuses_entries_out_of_order_or_without_their_folder() {
    let mut entries = good();
    entries.swap(0, 1);
    assert!(matches!(
        manifest(entries).check(),
        Err(ManifestError::Order(_))
    ));
    let entries = vec![file("Contents/x", Source::Unchanged, None)];
    assert!(matches!(
        manifest(entries).check(),
        Err(ManifestError::Order(_))
    ));
}

#[test]
fn refuses_fields_that_do_not_fit_the_kind() {
    type Change = dyn Fn(&mut Vec<Entry>);
    let changes: [&Change; 9] = [
        &|entries| entries[1].blob = Some("blobs/7.zst".into()),
        &|entries| entries[1].blob = None,
        &|entries| entries[3].blob = Some("blobs/0.zst".into()),
        &|entries| entries[1].sha256 = Some("AB".repeat(32)),
        &|entries| entries[1].mode = Some(0o4755),
        &|entries| entries[1].size = Some(MAX_FILE + 1),
        &|entries| entries[0].size = Some(1),
        &|entries| entries[5].mode = Some(0o755),
        &|entries| entries[5].target = None,
    ];
    for (index, change) in changes.iter().enumerate() {
        let mut entries = good();
        change(&mut entries);
        assert!(
            matches!(manifest(entries).check(), Err(ManifestError::Field { .. })),
            "change {index}"
        );
    }
}

#[test]
fn refuses_other_formats_and_unknown_fields() {
    let mut other = manifest(good());
    other.v = 2;
    assert_eq!(other.check(), Err(ManifestError::Format(2)));
    assert_eq!(manifest(Vec::new()).check(), Err(ManifestError::Count));
    let mut value = serde_json::to_value(manifest(good())).unwrap();
    value["entries"][0]["owner"] = "root".into();
    assert_eq!(
        Manifest::parse(&serde_json::to_vec(&value).unwrap()),
        Err(ManifestError::Unreadable)
    );
}

#[test]
fn removed_paths_are_plain_ordered_and_not_listed() {
    let with = |removed: &[&str]| {
        let mut manifest = manifest(good());
        manifest.removed = removed.iter().map(|path| (*path).to_owned()).collect();
        manifest.check()
    };
    let plan = with(&["Contents/MacOS/gone", "Contents/old.txt"]).unwrap();
    assert_eq!(plan.removed, ["Contents/MacOS/gone", "Contents/old.txt"]);
    assert!(matches!(
        with(&["Contents/old.txt", "Contents/MacOS/gone"]),
        Err(ManifestError::Removed(_))
    ));
    assert!(matches!(
        with(&["Contents/a", "Contents/a"]),
        Err(ManifestError::Removed(_))
    ));
    // A path the new bundle lists, in any case, is not removed.
    assert!(matches!(
        with(&["Contents/macos/APP"]),
        Err(ManifestError::Removed(_))
    ));
    assert!(matches!(
        with(&["../outside"]),
        Err(ManifestError::Path { .. })
    ));
    let mut manifest = manifest(good());
    manifest.removed = vec!["Contents/gone".into()];
    let text = serde_json::to_string(&manifest).unwrap();
    assert!(text.ends_with(r#""removed":["Contents/gone"]}"#), "{text}");
    manifest.removed.clear();
    assert!(
        !serde_json::to_string(&manifest)
            .unwrap()
            .contains("removed")
    );
}

#[test]
fn names_that_differ_only_in_unicode_form_are_duplicates() {
    let composed = "Contents/caf\u{e9}";
    let decomposed = "Contents/cafe\u{301}";
    let mut entries = good();
    entries.insert(1, file(decomposed, Source::Full, Some("blobs/0.zst")));
    entries.insert(2, file(composed, Source::Unchanged, None));
    for (index, entry) in entries.iter_mut().enumerate().skip(3) {
        if let Some(blob) = &mut entry.blob {
            *blob = format!("blobs/{}.zst", index - 2);
        }
    }
    let error = manifest(entries).check().unwrap_err();
    assert!(
        matches!(&error, ManifestError::Duplicate(path) if path == composed),
        "{error}"
    );
    assert_eq!(fold("A/CAFE\u{301}"), fold("a/caf\u{e9}"));
}
