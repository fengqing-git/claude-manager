use std::path::PathBuf;

use cm_conversations::Folder;

use super::*;

const APP: &str = "/Users/me/work/app";

struct Scratch {
    _directory: tempfile::TempDir,
    layout: ConversationLayout,
}

impl Scratch {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join("library");
        let private = directory.path().join("private");
        fs::create_dir_all(&library).unwrap();
        fs::create_dir_all(&private).unwrap();
        Self {
            layout: ConversationLayout {
                library,
                private,
                rules: Rules::new(vec![Folder::new(APP, APP)]),
            },
            _directory: directory,
        }
    }

    /// A library project folder with one conversation started in each of `cwds`.
    fn library(&self, name: &str, cwds: &[&str]) -> PathBuf {
        let folder = self.layout.library.join(name);
        fs::create_dir_all(&folder).unwrap();
        for (index, cwd) in cwds.iter().enumerate() {
            let record =
                format!("{{\"type\":\"summary\"}}\n{{\"type\":\"user\",\"cwd\":\"{cwd}\"}}\n");
            fs::write(folder.join(format!("{index}.jsonl")), record).unwrap();
        }
        folder
    }

    fn own(&self, name: &str) {
        fs::create_dir_all(self.layout.private.join(name)).unwrap();
    }
}

#[test]
fn library_folders_count_only_when_their_conversations_belong() {
    let scratch = Scratch::new();
    scratch.library("-Users-me-work-app", &[APP]);
    scratch.library("-Users-me-work-app-src", &["/Users/me/work/app/src", APP]);
    scratch.library("-Users-me-work-app-new", &[]);
    // `/Users/me/work/app-old` is a sibling with the same project code.
    scratch.library("-Users-me-work-app-old", &["/Users/me/work/app-old"]);
    scratch.library(
        "-Users-me-work-app-mixed",
        &[APP, "/Users/me/work/app-mixed"],
    );
    scratch.library("-Users-me-other", &["/Users/me/other"]);
    fs::write(scratch.layout.library.join("-Users-me-work-app-file"), "").unwrap();
    assert_eq!(count(&scratch.layout).unwrap(), 3);

    // The account's own folders join them; a name both have is shown once, and the
    // sibling's code is the account's own folder since the library's does not belong.
    scratch.own("-Users-me-work-app");
    scratch.own("-Users-me-work-app-old");
    scratch.own("-tmp-scratch");
    fs::write(scratch.layout.private.join("notes.txt"), "").unwrap();
    assert_eq!(count(&scratch.layout).unwrap(), 5);
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    let scratch = Scratch::new();
    let elsewhere = scratch.library("-Users-me-other", &["/Users/me/other"]);
    std::os::unix::fs::symlink(
        &elsewhere,
        scratch.layout.library.join("-Users-me-work-app-link"),
    )
    .unwrap();
    let folder = scratch.library("-Users-me-work-app", &[APP]);
    // A record that is a link to a sibling's conversation is not one of this folder's.
    std::os::unix::fs::symlink(elsewhere.join("0.jsonl"), folder.join("a.jsonl")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, scratch.layout.private.join("-tmp-link")).unwrap();
    assert_eq!(count(&scratch.layout).unwrap(), 1);
}

#[test]
fn without_its_own_folder_only_the_library_counts_and_without_the_library_nothing_does() {
    let scratch = Scratch::new();
    scratch.library("-Users-me-work-app", &[APP]);
    fs::remove_dir(&scratch.layout.private).unwrap();
    assert_eq!(count(&scratch.layout).unwrap(), 1);
    let mut gone = scratch.layout.clone();
    gone.library = gone.library.join("missing");
    assert!(count(&gone).is_err());
}

#[tokio::test]
async fn a_count_is_remembered_for_a_few_seconds_and_redone_for_new_rules() {
    let scratch = Scratch::new();
    let counts = Arc::new(ProjectCounts::default());
    let id = InstanceId::generate();
    let limit = Duration::from_secs(5);
    scratch.library("-Users-me-work-app", &[APP]);
    assert_eq!(counts.get(id, scratch.layout.clone(), limit).await, Some(1));
    scratch.own("-tmp-scratch");
    assert_eq!(
        counts.get(id, scratch.layout.clone(), limit).await,
        Some(1),
        "remembered"
    );

    let mut narrower = scratch.layout.clone();
    narrower.rules = Rules::default();
    assert_eq!(counts.get(id, narrower, limit).await, Some(1));

    let mut gone = scratch.layout.clone();
    gone.library = gone.library.join("missing");
    assert_eq!(counts.get(id, gone, limit).await, None);

    counts.keep_only(&[]);
    assert!(counts.lock().is_empty());
}

#[test]
fn a_folder_with_endless_entries_is_listed_only_so_far() {
    let scratch = Scratch::new();
    let folder = scratch.library("-Users-me-work-app", &[]);
    for index in 0..MAX_LISTED + 50 {
        fs::write(folder.join(format!("{index:05}.jsonl")), "").unwrap();
    }
    let opened = Directory::open(&folder).unwrap();
    assert_eq!(records(&opened).unwrap().len(), MAX_LISTED);
    assert_eq!(count(&scratch.layout).unwrap(), 1, "it is still judged");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        let unreadable = records(&opened);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(unreadable, None);
    }
}
