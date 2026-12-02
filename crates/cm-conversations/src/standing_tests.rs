use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::*;
use crate::Folder;

struct Disk {
    _guard: tempfile::TempDir,
    base: PathBuf,
}

impl Disk {
    /// `work/app` (shared), `work/app-old` and `secret` beside it.
    fn new() -> Self {
        let guard = tempfile::tempdir().unwrap();
        let base = guard.path().canonicalize().unwrap();
        for folder in ["work/app/src", "work/app-old", "secret", "links"] {
            fs::create_dir_all(base.join(folder)).unwrap();
        }
        Self {
            _guard: guard,
            base,
        }
    }

    fn path(&self, path: &str) -> String {
        self.base.join(path).to_str().unwrap().to_owned()
    }

    fn link(&self, at: &str, target: impl AsRef<Path>) {
        symlink(target, self.base.join(at)).unwrap();
    }

    fn rules(&self) -> Rules {
        let shared = self.path("work/app");
        Rules::new(vec![Folder::new(&shared, &shared)])
    }

    /// Where `cwd`, under the disk's folder, is now.
    fn standing(&self, cwd: &str) -> Standing {
        Judge::new(&self.rules()).standing(0, &self.path(cwd))
    }

    fn verdict(&self, cwds: &[&str]) -> Verdict {
        let cwds: Vec<String> = cwds.iter().map(|cwd| self.path(cwd)).collect();
        Judge::new(&self.rules()).verdict(0, cwds.iter().map(String::as_str))
    }
}

#[test]
fn a_path_written_inside_needs_no_look_at_the_disk() {
    let disk = Disk::new();
    for cwd in ["work/app", "work/app/src", "work/app/gone"] {
        assert_eq!(disk.standing(cwd), Standing::Inside, "{cwd}");
    }
    let verdict = disk.verdict(&["work/app", "work/app/src", "work/app/gone"]);
    assert_eq!(verdict, Verdict::Inside);
    assert!(verdict.is_lasting());
    assert!(verdict.is_shown(|| true) && verdict.is_shown(|| false));
}

#[test]
fn a_link_that_leads_inside_is_the_folder_it_leads_to() {
    let disk = Disk::new();
    disk.link("links/app", disk.path("work/app"));
    disk.link("links/work", "../work");
    disk.link("links/chain", "app/src");
    for (cwd, folder) in [
        ("links/app", "work/app"),
        ("links/app/src", "work/app/src"),
        ("links/work/app/src", "work/app/src"),
        ("links/chain", "work/app/src"),
    ] {
        assert_eq!(
            disk.standing(cwd),
            Standing::Linked(disk.path(folder)),
            "{cwd}"
        );
    }
    for cwds in [["work/app", "links/app"], ["links/app", "work/app"]] {
        let verdict = disk.verdict(&cwds);
        assert_eq!(verdict, Verdict::Linked);
        assert!(!verdict.is_lasting(), "a link may be pointed elsewhere");
        assert!(verdict.is_shown(|| false));
        assert!(!verdict.is_shown(|| true), "its own folder stays");
    }
}

#[test]
fn what_is_really_elsewhere_stays_hidden() {
    let disk = Disk::new();
    disk.link("links/secret", disk.path("secret"));
    disk.link("links/above", disk.path("work"));
    disk.link("work/app/out", disk.path("secret"));
    disk.link("links/app", disk.path("work/app"));
    fs::create_dir(disk.base.join("secret/app")).unwrap();
    for cwd in [
        "work/app-old",
        "work",
        "secret",
        "links/secret",
        "links/above",
        // In and out again.
        "links/app/out",
        "links/app/out/app",
        "links/app/..",
        "work/app/../app-old",
        "work/app/../../secret",
    ] {
        assert_eq!(disk.standing(cwd), Standing::Outside, "{cwd}");
        let verdict = disk.verdict(&[cwd]);
        assert_eq!(verdict, Verdict::Hidden(Hidden::Outside), "{cwd}");
        assert!(verdict.is_lasting() && !verdict.is_shown(|| false));
    }
    for cwd in ["", "work/app", "~/work/app", "C:\\work\\app"] {
        let standing = Judge::new(&disk.rules()).standing(0, cwd);
        assert_eq!(standing, Standing::Outside, "{cwd}");
    }
    let long = format!("{}/{}", disk.path("links"), "x".repeat(MAX_CWD));
    assert_eq!(
        Judge::new(&disk.rules()).standing(0, &long),
        Standing::Outside
    );
    assert_eq!(
        Judge::new(&disk.rules()).standing(1, &disk.path("work/app")),
        Standing::Outside
    );
}

/// What the text says is enough, as before links were followed: a conversation stays visible
/// when its folder goes, moves or turns out to be a link.
#[test]
fn following_never_hides_what_is_written_inside() {
    let disk = Disk::new();
    disk.link("work/app/out", disk.path("secret"));
    assert_eq!(disk.standing("work/app/out"), Standing::Inside);
    fs::remove_dir_all(disk.base.join("work/app")).unwrap();
    assert_eq!(disk.standing("work/app/src"), Standing::Inside);
}

#[test]
fn a_folder_that_is_not_there_now_is_not_outside() {
    let disk = Disk::new();
    fs::write(disk.base.join("links/file"), b"x").unwrap();
    for cwd in ["volume/app", "work/app-gone", "links/file"] {
        assert_eq!(disk.standing(cwd), Standing::Unresolved, "{cwd}");
    }
    let verdict = disk.verdict(&["work/app", "volume/app", "work/app"]);
    assert_eq!(verdict, Verdict::Hidden(Hidden::Unresolved));
    assert!(!verdict.is_lasting() && !verdict.is_shown(|| false));

    disk.link("volume", disk.path("work"));
    assert_eq!(
        disk.standing("volume/app"),
        Standing::Linked(disk.path("work/app"))
    );
    assert_eq!(disk.verdict(&["work/app", "volume/app"]), Verdict::Linked);

    // Nor is anything, while the shared folder itself is away.
    fs::rename(disk.base.join("work/app"), disk.base.join("away")).unwrap();
    assert_eq!(disk.standing("secret"), Standing::Unresolved);
}

#[test]
fn one_conversation_from_elsewhere_decides_for_the_folder() {
    let disk = Disk::new();
    let verdict = disk.verdict(&["work/app", "volume/app", "work/app-old"]);
    assert_eq!(verdict, Verdict::Hidden(Hidden::Outside));
    let none = disk.verdict(&[]);
    assert_eq!(none, Verdict::Unsaid);
    assert!(none.is_shown(|| false));
    assert!(!none.is_shown(|| true), "its own folder stays");
    assert!(
        !none.is_lasting(),
        "its first conversation may say elsewhere"
    );
}

#[test]
fn a_folder_is_told_by_what_it_is_not_by_how_it_is_written() {
    let disk = Disk::new();
    let shouted = disk.path("work/APP/src");
    if !Path::new(&shouted).exists() {
        return; // a disk that tells case apart
    }
    assert_eq!(
        Judge::new(&disk.rules()).standing(0, &shouted),
        Standing::Linked(disk.path("work/app/src"))
    );
}

#[test]
fn a_conversation_is_listed_by_the_folder_its_link_leads_to() {
    let disk = Disk::new();
    disk.link("links/app", disk.path("work/app"));
    let rules = disk.rules();
    let judge = Judge::new(&rules);
    let project = Path::new("/library").join(&rules.folders[0].host_key);
    for (cwd, listed) in [
        ("links/app/src", "work/app/src"),
        ("work/app", "work/app"),
        ("secret", "secret"),
        ("links/gone", "links/gone"),
    ] {
        assert_eq!(
            judge.listed(&project, disk.path(cwd)),
            disk.path(listed),
            "{cwd}"
        );
    }
    let elsewhere = disk.path("links/app");
    assert_eq!(
        judge.listed(Path::new("/own/-home-me"), elsewhere.clone()),
        elsewhere
    );
}
