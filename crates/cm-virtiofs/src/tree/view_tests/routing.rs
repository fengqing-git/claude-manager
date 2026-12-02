//! Which side a first-level name leads to, what the root lists, and where new folders go.

use cm_conversations::project_key;

use super::*;

#[test]
fn names_lead_to_the_library_or_the_accounts_own_folder() {
    let fixture = Fixture::new(&["/x/app"]);
    fixture.library_project("-x-app", "/x/app");
    fixture.library_project("-x-app-web", "/x/app/web");
    fs::create_dir(fixture.own("notes")).expect("mkdir");
    fs::create_dir(fixture.own("-y-z")).expect("mkdir");

    let project = fixture
        .lookup(fixture.root, "-x-app")
        .expect("library project");
    assert_eq!(fixture.list(project), [format!("{SESSION}.jsonl")]);
    fixture.touch(project, "custom-title.json");
    assert!(fixture.library("-x-app/custom-title.json").exists());

    let web = fixture
        .lookup(fixture.root, "-x-app-web")
        .expect("subfolder");
    assert_eq!(fixture.list(web), [format!("{SESSION}.jsonl")]);

    let notes = fixture.lookup(fixture.root, "notes").expect("own folder");
    fixture.touch(notes, "kept");
    assert!(fixture.own("notes/kept").exists());
    assert!(fixture.lookup(fixture.root, "-y-z").is_ok());
    assert_eq!(
        fixture.lookup(fixture.root, "-x-app-gone"),
        Err(Errno::ENOENT)
    );

    // Deep enough that the small fd cache forgets the top: the walk back down must start from
    // the library's root, not the account's.
    let mut parent = project;
    for depth in 0..6 {
        parent = fixture.mkdir(parent, &format!("d{depth}")).expect("mkdir");
        assert!(fixture.lookup(parent, "nothing").is_err());
    }
    for index in 0..6 {
        let filler = fixture.mkdir(notes, &format!("f{index}")).expect("mkdir");
        assert!(fixture.lookup(filler, "nothing").is_err());
    }
    fixture.touch(parent, "deep");
    assert!(fixture.library("-x-app/d0/d1/d2/d3/d4/d5/deep").exists());
    assert!(fixture.tree.get_attr(project, None).is_ok());
}

#[test]
fn a_listing_joins_both_sides_and_the_library_wins_a_clash() {
    let fixture = Fixture::new(&["/x/app"]);
    fixture.library_project("-x-app", "/x/app");
    fs::create_dir(fixture.library("-x-app-empty")).expect("mkdir");
    fixture.library_project("-x-app-used", "/x/app/used");
    fixture.library_project("-elsewhere", "/elsewhere");
    fs::write(fixture.library("-x-app-file"), b"not a project").expect("write");
    fs::create_dir(fixture.own("-x-app")).expect("mkdir");
    fs::write(fixture.own("-x-app/own-only"), b"x").expect("write");
    fs::create_dir(fixture.own("mine")).expect("mkdir");

    assert_eq!(
        fixture.list(fixture.root),
        ["-x-app", "-x-app-used", "mine"]
    );
    let project = fixture.lookup(fixture.root, "-x-app").expect("lookup");
    assert_eq!(fixture.list(project), [format!("{SESSION}.jsonl")]);

    let listing = fixture.listing(fixture.root, true);
    let listed = |text: &str| {
        listing
            .nodes
            .iter()
            .find(|(name, _)| name == text)
            .and_then(|(_, node)| *node)
    };
    assert_eq!(listed("-x-app"), Some(project));
    let mine = listed("mine").expect("an entry for the own folder");
    assert_eq!(fixture.lookup(fixture.root, "mine"), Ok(mine));
}

#[test]
fn a_sibling_with_the_same_code_stays_hidden() {
    let fixture = Fixture::new(&["/x/app"]);
    fixture.library_project("-x-app-old", "/x/app-old");
    fs::create_dir(fixture.own("-x-app-old")).expect("mkdir");
    fs::write(fixture.own("-x-app-old/mine.txt"), b"x").expect("write");
    fixture.library_project("-x-app-older", "/x/app-older");
    // One record of the folder says inside, another says the sibling: not shown.
    fixture.library_project("-x-app-mixed", "/x/app/mixed");
    let second = format!("{NEW_SESSION}.jsonl");
    write_record(
        &fixture.library("-x-app-mixed").join(second),
        "/x/app-mixed",
    );

    assert_eq!(fixture.list(fixture.root), ["-x-app-old"]);
    let own = fixture
        .lookup(fixture.root, "-x-app-old")
        .expect("own folder");
    assert_eq!(fixture.list(own), ["mine.txt"]);
    assert_eq!(
        fixture.mkdir(fixture.root, "-x-app-old"),
        Err(Errno::EEXIST)
    );
    assert_eq!(
        fixture.lookup(fixture.root, "-x-app-mixed"),
        Err(Errno::ENOENT)
    );

    assert_eq!(
        fixture.lookup(fixture.root, "-x-app-older"),
        Err(Errno::ENOENT)
    );
    let made = fixture.mkdir(fixture.root, "-x-app-older").expect("mkdir");
    fixture.touch(made, "note");
    assert!(fixture.own("-x-app-older/note").exists());
    assert!(!fixture.library("-x-app-older/note").exists());
}

#[test]
fn a_new_project_folder_is_made_in_the_library() {
    let fixture = Fixture::new(&[]);
    let project = |at: &str| {
        let path = fixture.base.join(at);
        fs::create_dir_all(&path).expect("mkdir");
        path.to_str().expect("a plain path").to_owned()
    };
    let app = project("work/app");
    let [new, two] = ["work/app/new", "work/app/two"].map(|at| project_key(&project(at)));
    fixture
        .tree
        .replace(vec![view_share(&fixture.base, "library", &[&app])])
        .expect("replace");
    fs::create_dir(fixture.own(&two)).expect("mkdir");

    let made = fixture.mkdir(fixture.root, &new).expect("mkdir");
    assert!(fixture.library(&new).is_dir());
    assert!(!fixture.own(&new).exists());
    fixture.touch(made, &format!("{SESSION}.jsonl"));
    assert!(fixture.library(&format!("{new}/{SESSION}.jsonl")).exists());
    assert_eq!(fixture.lookup(fixture.root, &new), Ok(made));
    assert_eq!(fixture.list(fixture.root), [new.clone(), two.clone()]);

    assert_eq!(fixture.mkdir(fixture.root, &new), Err(Errno::EEXIST));
    assert_eq!(
        fixture.create(fixture.root, &new).map(drop),
        Err(Errno::EEXIST)
    );
    // The account's own folder of a library name stays where it is.
    assert_eq!(fixture.mkdir(fixture.root, &two), Err(Errno::EEXIST));
    assert!(!fixture.library(&two).exists());
    // A name outside every shared folder is the account's.
    fixture.mkdir(fixture.root, "-home-me").expect("mkdir");
    assert!(fixture.own("-home-me").is_dir());
}
