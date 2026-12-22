use std::fs;
use std::path::Path;

use cm_conversations::{Folder, Rules};

use super::*;

const SESSION: &str = "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8";
const OTHER: &str = "7a2e3d4c-5b6f-4071-9283-a4b5c6d7e8f9";

fn record(path: &Path, cwd: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!("{{\"type\":\"user\",\"cwd\":\"{cwd}\",\"sessionId\":\"x\"}}\n"),
    )
    .unwrap();
}

fn file(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"{}\n").unwrap();
}

struct Fixture {
    _root: tempfile::TempDir,
    library: PathBuf,
    private: PathBuf,
    archive: PathBuf,
    merged: PathBuf,
    places: HostPlaces,
}

/// An account that shares `/Users/me/app` with Linux at the same path, as on a Mac.
fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let library = root.path().join("library");
    let private = root.path().join("private");
    let archive = root.path().join("instance/host-project-sessions/archive");
    let merged = root.path().join("instance/conversations-merged");
    fs::create_dir_all(&library).unwrap();
    let layout = ConversationLayout {
        library: library.clone(),
        private: private.clone(),
        rules: Rules::new(vec![Folder::new("/Users/me/app", "/Users/me/app")]),
    };
    let places = HostPlaces {
        layout: Some(layout),
        archive: archive.clone(),
        merged: merged.clone(),
    };
    Fixture {
        _root: root,
        library,
        private,
        archive,
        merged,
        places,
    }
}

#[test]
fn removes_the_record_and_its_folder_wherever_the_account_sees_them() {
    let fixture = fixture();
    let app = fixture.library.join("-Users-me-app");
    let worktree = fixture.library.join("-Users-me-app--claude-worktrees-fix");
    let own = fixture.private.join("-home-zoe-notes");
    record(&app.join(format!("{SESSION}.jsonl")), "/Users/me/app");
    file(&app.join(format!("{SESSION}/subagents/agent-1.jsonl")));
    file(&app.join(format!("{SESSION}/custom-title.json")));
    record(
        &worktree.join(format!("{SESSION}.jsonl")),
        "/Users/me/app/.claude/worktrees/fix",
    );
    record(&own.join(format!("{SESSION}.jsonl")), "/home/zoe/notes");
    file(
        &fixture
            .archive
            .join(format!("conflict-host-{SESSION}.jsonl")),
    );
    file(&fixture.archive.join(format!("conflict-vm-{SESSION}.jsonl")));

    let kept = [
        app.join(format!("{OTHER}.jsonl")),
        app.join(format!("{OTHER}/subagents/agent-1.jsonl")),
        app.join("memory/MEMORY.md"),
        fixture.archive.join(format!("conflict-host-{OTHER}.jsonl")),
    ];
    for path in &kept {
        file(path);
    }

    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 6);
    assert!(!app.join(format!("{SESSION}.jsonl")).exists());
    assert!(!app.join(SESSION).exists());
    assert!(!worktree.join(format!("{SESSION}.jsonl")).exists());
    assert!(!own.join(format!("{SESSION}.jsonl")).exists());
    assert!(
        !fixture
            .archive
            .join(format!("conflict-vm-{SESSION}.jsonl"))
            .exists()
    );
    for path in &kept {
        assert!(path.exists(), "{} was removed", path.display());
    }
    assert!(app.is_dir() && worktree.is_dir() && own.is_dir());

    // Nothing is left to remove the second time.
    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 0);
}

#[test]
fn copies_kept_when_the_accounts_own_went_to_the_library_go_too() {
    let fixture = fixture();
    let app = fixture.library.join("-Users-me-app");
    let first = fixture.merged.join("-Users-me-app");
    let second = fixture.merged.join("-Users-me-app~2");
    record(&app.join(format!("{SESSION}.jsonl")), "/Users/me/app");
    for copy in [&first, &second] {
        record(&copy.join(format!("{SESSION}.jsonl")), "/Users/me/app");
        file(&copy.join(format!("{SESSION}/subagents/agent-1.jsonl")));
    }

    let kept = [
        first.join(format!("{OTHER}.jsonl")),
        first.join(format!("{OTHER}/subagents/agent-1.jsonl")),
        first.join("memory/MEMORY.md"),
    ];
    for path in &kept {
        file(path);
    }

    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 5);
    assert!(!app.join(format!("{SESSION}.jsonl")).exists());
    for copy in [&first, &second] {
        assert!(!copy.join(format!("{SESSION}.jsonl")).exists());
        assert!(!copy.join(SESSION).exists());
    }
    for path in &kept {
        assert!(path.exists(), "{} was removed", path.display());
    }
    assert!(first.is_dir() && second.is_dir());
}

#[test]
fn leaves_what_the_account_cannot_see() {
    let fixture = fixture();
    // Not a shared folder at all.
    let secret = fixture.library.join("-Users-me-secret");
    // A sibling whose code starts like the shared folder's: `/Users/me/app-b`.
    let sibling = fixture.library.join("-Users-me-app-b");
    record(&secret.join(format!("{SESSION}.jsonl")), "/Users/me/secret");
    record(&sibling.join(format!("{SESSION}.jsonl")), "/Users/me/app-b");

    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 0);
    assert!(secret.join(format!("{SESSION}.jsonl")).exists());
    assert!(sibling.join(format!("{SESSION}.jsonl")).exists());
}

#[cfg(unix)]
#[test]
fn removes_links_named_after_the_session_but_not_what_they_name() {
    let fixture = fixture();
    let app = fixture.library.join("-Users-me-app");
    let outside = fixture._root.path().join("outside");
    file(&outside.join("precious.txt"));
    fs::create_dir_all(&app).unwrap();
    std::os::unix::fs::symlink(&outside, app.join(SESSION)).unwrap();
    // A project folder that is a link is not one of the library's.
    std::os::unix::fs::symlink(&outside, fixture.library.join("-Users-me-app-linked")).unwrap();
    file(&outside.join(format!("{SESSION}.jsonl")));

    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 1);
    assert!(!app.join(SESSION).exists());
    assert!(outside.join("precious.txt").exists());
    assert!(outside.join(format!("{SESSION}.jsonl")).exists());
}

#[cfg(unix)]
#[test]
fn links_among_the_kept_copies_are_not_followed() {
    let fixture = fixture();
    let app = fixture.merged.join("-Users-me-app");
    let outside = fixture._root.path().join("outside");
    file(&outside.join("precious.txt"));
    file(&outside.join(format!("{SESSION}.jsonl")));
    fs::create_dir_all(&app).unwrap();
    std::os::unix::fs::symlink(&outside, app.join(SESSION)).unwrap();
    std::os::unix::fs::symlink(&outside, fixture.merged.join("-Users-me-app~2")).unwrap();

    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 1);
    assert!(!app.join(SESSION).exists());
    assert!(outside.join("precious.txt").exists());
    assert!(outside.join(format!("{SESSION}.jsonl")).exists());
}

#[test]
fn without_the_view_only_the_kept_copies_go() {
    let mut fixture = fixture();
    let app = fixture.library.join("-Users-me-app");
    let copy = fixture.merged.join("-Users-me-app");
    record(&app.join(format!("{SESSION}.jsonl")), "/Users/me/app");
    file(
        &fixture
            .archive
            .join(format!("conflict-host-{SESSION}.jsonl")),
    );
    record(&copy.join(format!("{SESSION}.jsonl")), "/Users/me/app");
    file(&copy.join(format!("{SESSION}/subagents/agent-1.jsonl")));
    fixture.places.layout = None;

    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 3);
    assert!(app.join(format!("{SESSION}.jsonl")).exists());
    assert!(!copy.join(format!("{SESSION}.jsonl")).exists());
    assert!(!copy.join(SESSION).exists());
}

#[test]
fn refuses_anything_but_a_session_id() {
    let fixture = fixture();
    let app = fixture.library.join("-Users-me-app");
    file(&app.join("x.jsonl"));
    for bad in [
        "",
        "..",
        "x",
        "*",
        "../-Users-me-app",
        "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8/..",
    ] {
        let refused = remove(&fixture.places, bad).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{bad}");
    }
    assert!(app.join("x.jsonl").exists());
}

#[cfg(unix)]
#[test]
fn a_failure_leaves_the_record_so_deleting_again_finishes() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = fixture();
    let app = fixture.library.join("-Users-me-app");
    record(&app.join(format!("{SESSION}.jsonl")), "/Users/me/app");
    let locked = app.join(format!("{SESSION}/subagents"));
    file(&locked.join("agent-1.jsonl"));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();

    assert!(remove(&fixture.places, SESSION).is_err());
    assert!(
        app.join(format!("{SESSION}.jsonl")).exists(),
        "the record stays while its folder could not go"
    );

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 2);
    assert!(!app.join(format!("{SESSION}.jsonl")).exists());
    assert!(!app.join(SESSION).exists());
}

#[cfg(unix)]
#[test]
fn a_kept_copy_that_cannot_go_leaves_the_record_too() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = fixture();
    let app = fixture.library.join("-Users-me-app");
    let copy = fixture.merged.join("-Users-me-app");
    record(&app.join(format!("{SESSION}.jsonl")), "/Users/me/app");
    record(&copy.join(format!("{SESSION}.jsonl")), "/Users/me/app");
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o500)).unwrap();

    assert!(remove(&fixture.places, SESSION).is_err());
    assert!(app.join(format!("{SESSION}.jsonl")).exists());

    fs::set_permissions(&copy, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 2);
    assert!(!app.join(format!("{SESSION}.jsonl")).exists());
    assert!(!copy.join(format!("{SESSION}.jsonl")).exists());
}

/// A conversation the library holds under a link's name for the shared folder: the account sees
/// it, and so may delete it, unless it has a folder of its own by that name.
#[cfg(target_os = "macos")]
#[test]
fn a_copy_seen_through_a_link_goes_and_one_that_is_not_seen_stays() {
    use cm_conversations::project_key;

    let mut fixture = fixture();
    let base = fixture._root.path().canonicalize().unwrap();
    fs::create_dir_all(base.join("work/app/src")).unwrap();
    std::os::unix::fs::symlink(base.join("work"), base.join("link")).unwrap();
    let path = |at: &str| base.join(at).to_str().unwrap().to_owned();
    let shared = path("work/app");
    if let Some(layout) = &mut fixture.places.layout {
        layout.rules = Rules::new(vec![Folder::new(&shared, &shared)]);
    }
    let name = format!("{SESSION}.jsonl");
    let whole = project_key(&shared);
    let part = project_key(&path("work/app/src"));
    record(&fixture.library.join(&whole).join(&name), &path("link/app"));
    record(
        &fixture.library.join(&part).join(&name),
        &path("link/app/src"),
    );
    record(
        &fixture.private.join(&part).join(&name),
        &path("work/app/src"),
    );

    assert_eq!(remove(&fixture.places, SESSION).unwrap(), 2);
    assert!(!fixture.library.join(&whole).join(&name).exists());
    assert!(!fixture.private.join(&part).join(&name).exists());
    assert!(
        fixture.library.join(&part).join(&name).exists(),
        "the account never saw this one"
    );
}
