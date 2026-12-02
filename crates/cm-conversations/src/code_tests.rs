use std::fs;
use std::path::PathBuf;

use super::*;

struct Disk {
    _guard: tempfile::TempDir,
    base: PathBuf,
}

impl Disk {
    fn new(folders: &[&str]) -> Self {
        let guard = tempfile::tempdir().unwrap();
        let base = guard.path().canonicalize().unwrap();
        let disk = Self {
            _guard: guard,
            base,
        };
        for folder in folders {
            fs::create_dir_all(disk.base.join(folder)).unwrap();
        }
        disk
    }

    fn path(&self, at: &str) -> String {
        self.base.join(at).to_str().unwrap().to_owned()
    }

    /// Whether the code of `at` tells that it is inside `shared`.
    fn tells(&self, shared: &str, at: &str) -> bool {
        let shared = self.path(shared);
        is_only_inside(&Folder::new(&shared, &shared), &project_key(&self.path(at)))
    }
}

#[test]
fn a_code_only_folders_inside_have_tells() {
    let disk = Disk::new(&["work/app/src/a-b.c", "work/application", "work/ap", "other"]);
    for at in ["work/app", "work/app/src", "work/app/src/a-b.c"] {
        assert!(disk.tells("work/app", at), "{at}");
        assert!(disk.tells("work", at), "{at}");
    }
    // Both inside: wherever it is, the account has it.
    let disk = Disk::new(&["work/app-web", "work/app/web"]);
    assert!(disk.tells("work", "work/app-web"));
}

#[test]
fn a_code_a_folder_elsewhere_has_does_not() {
    let disk = Disk::new(&["work/app/backend", "work/app-backend/src", "work/app.x"]);
    assert!(!disk.tells("work/app", "work/app-backend"));
    assert!(!disk.tells("work/app-backend", "work/app-backend"));
    assert!(disk.tells("work/app-backend", "work/app-backend/src"));
    // Above the shared folder too.
    let disk = Disk::new(&["a/b/c", "a-b/c"]);
    assert!(!disk.tells("a/b", "a/b/c"));
    assert!(!disk.tells("a-b", "a-b/c"));
    assert!(!disk.tells("a-b", "a-b"));
    let disk = Disk::new(&["a/b/c", "a-b"]);
    assert!(!disk.tells("a-b", "a-b"));
    assert!(disk.tells("a/b", "a/b/c"));
}

#[test]
fn a_code_no_folder_has_tells_nothing() {
    let disk = Disk::new(&["work/app/src", "other"]);
    for at in ["work/app/gone", "work/app-old", "work/app/src/x"] {
        assert!(!disk.tells("work/app", at), "{at}");
    }
    assert!(!disk.tells("work/gone", "work/gone"));
    assert!(!disk.tells("work/app", "other"));
    let shared = disk.path("work/app");
    let folder = Folder::new(&shared, &shared);
    assert!(!is_only_inside(&folder, ""));
    assert!(!is_only_inside(&folder, "-é"));
    assert!(!is_only_inside(&Folder::new("app", "app"), "app"));
    // A file is no folder.
    fs::write(disk.base.join("work/app/file"), b"").unwrap();
    assert!(!disk.tells("work/app", "work/app/file"));
}

#[cfg(unix)]
#[test]
fn a_link_is_no_folder() {
    let disk = Disk::new(&["work/app", "elsewhere/backend"]);
    let link = |target: &str, at: &str| {
        std::os::unix::fs::symlink(disk.path(target), disk.base.join(at)).unwrap();
    };
    link("elsewhere/backend", "work/app/backend");
    assert!(!disk.tells("work/app", "work/app/backend"));
    fs::create_dir(disk.base.join("work/app/web")).unwrap();
    link("elsewhere", "work/app-web");
    assert!(disk.tells("work/app", "work/app/web"));
}

#[cfg(unix)]
#[test]
fn a_place_that_cannot_be_listed_is_not_ruled_out() {
    use std::os::unix::fs::PermissionsExt as _;

    let disk = Disk::new(&["work/app/backend/src", "work/app-backend", "work/app/web"]);
    let close = |mode| {
        let permissions = fs::Permissions::from_mode(mode);
        fs::set_permissions(disk.base.join("work/app-backend"), permissions).unwrap();
    };
    close(0o000);
    assert!(!disk.tells("work/app", "work/app/backend/src"));
    assert!(disk.tells("work/app", "work/app/web"));
    close(0o700);
    assert!(disk.tells("work/app", "work/app/backend/src"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_folder_macos_asks_about_is_not_listed() {
    let disk = Disk::new(&["Documents", "Documents-old/api"]);
    assert!(!disk.tells("Documents-old", "Documents-old/api"));
}

#[test]
fn letters_compare_without_case() {
    let disk = Disk::new(&["work/App/Api"]);
    assert!(disk.tells("work/App", "work/App/api"));
    let disk = Disk::new(&["work/app/api", "work/App-API"]);
    assert!(!disk.tells("work/app", "work/app/api"));
}

#[test]
fn a_name_taken_apart_on_the_disk_is_the_one_claude_code_knows() {
    // Names as macOS may hold them, and as Claude Code puts them together.
    for (apart, together) in [
        ("cafe\u{301}", "caf\u{e9}"),
        ("e\u{302}\u{301}", "\u{1ebf}"),
        ("\u{30ab}\u{3099}", "\u{30ac}"),
        ("\u{1112}\u{1161}\u{11ab}", "\u{d55c}"),
        ("\u{5c08}\u{6848}", "\u{5c08}\u{6848}"),
    ] {
        let disk = Disk::new(&[&format!("work/{apart}")]);
        assert!(
            disk.tells("work", &format!("work/{together}")),
            "{together}"
        );
        assert!(disk.tells("work", &format!("work/{apart}")), "{together}");
    }
}

#[test]
fn a_code_that_was_cut_still_tells() {
    let deep = format!("work/{}/{}/end", "x".repeat(120), "y".repeat(120));
    let disk = Disk::new(&[&deep, "work/other"]);
    assert!(disk.path(&deep).len() > 250);
    assert!(disk.tells("work", &deep));
    assert!(!disk.tells("work", &format!("{deep}/gone")));
    let sibling = deep.replacen("work/", "work-", 1);
    fs::create_dir_all(disk.base.join(&sibling)).unwrap();
    assert!(
        disk.tells("work", &deep),
        "the code of the other is cut with another hash"
    );
}

#[test]
fn looking_is_bounded() {
    let disk = Disk::new(&["work/app"]);
    for index in 0..MAX_LISTED {
        fs::create_dir_all(disk.base.join(format!("work/app/a/{index}"))).unwrap();
    }
    let shared = disk.path("work/app");
    let folder = Folder::new(&shared, &shared);
    let mut walk = Walk {
        code: &folder.host_key,
        listed: MAX_LISTED,
        entries: 0,
    };
    assert_eq!(walk.is_outside(Path::new(&shared)), None);
    walk.listed = 0;
    walk.entries = MAX_ENTRIES;
    assert_eq!(walk.is_outside(Path::new(&shared)), None);
    walk.entries = 0;
    assert_eq!(walk.is_outside(Path::new(&shared)), Some(false));
}
