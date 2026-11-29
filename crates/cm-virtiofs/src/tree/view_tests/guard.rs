//! What the library refuses, what it records, and how new rules take effect.

use std::os::unix::fs::PermissionsExt;

use super::*;

#[test]
fn records_in_the_library_cannot_be_removed_or_replaced() {
    let fixture = Fixture::new(&["/x/app"]);
    fixture.library_project("-x-app", "/x/app");
    let record = format!("{SESSION}.jsonl");
    fs::create_dir_all(fixture.library(&format!("-x-app/{SESSION}/subagents"))).expect("mkdir");
    fs::write(
        fixture.library(&format!("-x-app/{SESSION}/subagents/agent-1.jsonl")),
        b"{}",
    )
    .expect("write");
    fs::write(
        fixture.library(&format!("-x-app/{SESSION}/custom-title.json")),
        b"{}",
    )
    .expect("write");
    fs::create_dir(fixture.own("mine")).expect("mkdir");
    fs::write(fixture.own("mine/a.jsonl"), b"{}").expect("write");

    let project = fixture.lookup(fixture.root, "-x-app").expect("lookup");
    let session = fixture.lookup(project, SESSION).expect("lookup");
    let subagents = fixture.lookup(session, "subagents").expect("lookup");
    let tree = &fixture.tree;
    assert_eq!(tree.unlink(project, name(&record)), Err(Errno::EPERM));
    assert_eq!(
        tree.unlink(subagents, name("agent-1.jsonl")),
        Err(Errno::EPERM)
    );
    assert_eq!(tree.unlink(session, name("custom-title.json")), Ok(()));

    fixture.touch(project, "notes.txt");
    let replace = RenameMode::Replace;
    assert_eq!(
        fixture.rename((project, &record), (project, "moved.txt"), replace),
        Errno::EPERM
    );
    assert_eq!(
        fixture.rename((project, "notes.txt"), (project, &record), replace),
        Errno::EPERM
    );
    assert_eq!(
        fixture.rename(
            (project, "notes.txt"),
            (project, &record),
            RenameMode::Exchange
        ),
        Errno::EPERM
    );
    assert_eq!(
        fixture.rename((project, "notes.txt"), (project, "notes2.txt"), replace),
        Errno::UnknownErrno
    );
    let mine = fixture.lookup(fixture.root, "mine").expect("lookup");
    assert_eq!(
        fixture.rename((project, "notes2.txt"), (mine, "notes"), replace),
        Errno::EXDEV
    );
    let notes = fixture.lookup(project, "notes2.txt").expect("lookup");
    assert_eq!(
        tree.link(notes, mine, name("linked")).map(drop),
        Err(Errno::EXDEV)
    );

    // First level: the library's folders stay, and no rename touches a library name.
    assert_eq!(
        tree.remove_directory(fixture.root, name("-x-app")),
        Err(Errno::EPERM)
    );
    assert_eq!(tree.unlink(fixture.root, name("-x-app")), Err(Errno::EPERM));
    for (old, new) in [
        ("-x-app", "-x-app2"),
        ("mine", "-x-app-z"),
        ("mine", "-x-app"),
    ] {
        assert_eq!(
            fixture.rename((fixture.root, old), (fixture.root, new), replace),
            Errno::EPERM,
            "{old} -> {new}"
        );
    }
    assert_eq!(
        fixture.rename((fixture.root, "mine"), (fixture.root, "mine2"), replace),
        Errno::UnknownErrno
    );

    let empty = fixture.mkdir(project, "empty").expect("mkdir");
    tree.forget(empty, 1);
    assert_eq!(tree.remove_directory(project, name("empty")), Ok(()));
    assert!(fixture.library(&format!("-x-app/{record}")).exists());
    assert!(
        fixture
            .library(&format!("-x-app/{SESSION}/subagents/agent-1.jsonl"))
            .exists()
    );

    // The account's own folder has no such guard.
    let mine = fixture.lookup(fixture.root, "mine2").expect("lookup");
    assert_eq!(tree.unlink(mine, name("a.jsonl")), Ok(()));
}

#[test]
fn starting_a_conversation_in_the_library_records_its_origin() {
    let fixture = Fixture::new(&["/x/app"]);
    fixture.library_project("-x-app", "/x/app");
    fs::create_dir(fixture.own("mine")).expect("mkdir");
    let project = fixture.lookup(fixture.root, "-x-app").expect("lookup");
    let started = format!("{NEW_SESSION}.jsonl");

    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis() as u64;
    fixture.touch(project, &started);
    let origins = fixture.origin_lines();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].session, NEW_SESSION);
    assert_eq!(origins[0].project, "-x-app");
    assert_eq!(origins[0].account, "a-1");
    assert!(origins[0].at >= before);
    let mode = fs::metadata(fixture.base.join("origins.jsonl"))
        .expect("origin log")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    // Opening the same record again, or anything that is not a main record, adds nothing.
    fixture.touch(project, &started);
    fixture.touch(project, "custom-title.json");
    let session = fixture.mkdir(project, NEW_SESSION).expect("mkdir");
    fixture.touch(session, &format!("{SESSION}.jsonl"));
    let mine = fixture.lookup(fixture.root, "mine").expect("lookup");
    fixture.touch(mine, &started);
    assert_eq!(fixture.origin_lines().len(), 1);

    let other = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";
    fixture
        .tree
        .make_node(project, name(&format!("{other}.jsonl")), 0o100644, 0)
        .expect("mknod");
    let origins = fixture.origin_lines();
    assert_eq!(origins.len(), 2);
    assert_eq!(origins[1].session, other);
}

#[test]
fn new_rules_apply_in_place_and_revoke_only_what_they_drop() {
    let fixture = Fixture::new(&["/x/app"]);
    fixture.library_project("-x-app", "/x/app");
    fixture.library_project("-y-b", "/y/b");
    let tree = &fixture.tree;
    let project = fixture.lookup(fixture.root, "-x-app").expect("lookup");
    let (file, fh) = fixture
        .create(project, "custom-title.json")
        .expect("create");
    assert_eq!(fixture.lookup(fixture.root, "-y-b"), Err(Errno::ENOENT));

    let base = &fixture.base;
    tree.replace(vec![view_share(base, "library", &["/x/app", "/y/b"])])
        .expect("replace");
    let written = tree.file_for_write(file, fh).expect("handle survives");
    nix::unistd::write(&written, b"{}").expect("write");
    assert_eq!(
        fs::read(fixture.library("-x-app/custom-title.json")).expect("read"),
        b"{}"
    );
    assert_eq!(fixture.lookup(ROOT_NODE, KEY), Ok(fixture.root));
    let added = fixture
        .lookup(fixture.root, "-y-b")
        .expect("now in the library");
    assert_eq!(fixture.list(added), [format!("{SESSION}.jsonl")]);

    tree.replace(vec![view_share(base, "library", &["/y/b"])])
        .expect("replace");
    assert_eq!(fixture.lookup(fixture.root, "-x-app"), Err(Errno::ENOENT));
    assert_eq!(tree.get_attr(project, None).map(drop), Err(Errno::ESTALE));
    assert_eq!(tree.file_for_write(file, fh).map(drop), Err(Errno::ESTALE));
    assert!(tree.get_attr(added, None).is_ok());
    assert_eq!(fixture.list(fixture.root), ["-y-b"]);

    // Another library is another share.
    tree.replace(vec![view_share(base, "other-library", &["/y/b"])])
        .expect("replace");
    assert_eq!(
        tree.get_attr(fixture.root, None).map(drop),
        Err(Errno::ESTALE)
    );
}

#[test]
fn the_library_must_be_apart_from_the_accounts_folder() {
    let fixture = Fixture::new(&["/x/app"]);
    fs::create_dir(fixture.own("inner")).expect("mkdir");
    for library in ["own", "own/inner"] {
        let share = view_share(&fixture.base, library, &["/x/app"]);
        assert!(fixture.tree.replace(vec![share]).is_err(), "{library}");
    }
}
