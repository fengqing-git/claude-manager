use super::super::roots::{SharedDirectory, SharedRoots};
use super::super::session::Session;
use super::ConversationView;
use cm_conversations::{Folder, Origin, Rules};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SESSION: &str = "0b6a2f9e-5c1d-4e8a-9f3b-2a7c6d8e1f40";
const OTHER_SESSION: &str = "7d1e4c2a-9b3f-4a6e-8c5d-1f2e3a4b5c6d";
const APP: &str = "/Users/me/work/app";
const APP_KEY: &str = "-Users-me-work-app";

struct Fixture {
    _temp: tempfile::TempDir,
    private: PathBuf,
    library: PathBuf,
    origins: PathBuf,
    roots: Arc<SharedRoots>,
    session: Session,
    id: u32,
}

fn mac(paths: &[&str]) -> Rules {
    Rules::new(paths.iter().map(|path| Folder::new(path, path)).collect())
}

fn transcript(project: &Path, name: &str, cwd: &str) {
    fs::create_dir_all(project).unwrap();
    let line = serde_json::json!({ "type": "user", "cwd": cwd });
    fs::write(project.join(name), format!("{line}\n")).unwrap();
}

fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn fields(values: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        string(&mut out, value);
    }
    out
}

fn skip_attrs(bytes: &[u8], mut at: usize) -> usize {
    let flags = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    at += 4;
    for (bit, size) in [(1, 8), (2, 8), (4, 4), (8, 8)] {
        if flags & bit != 0 {
            at += size;
        }
    }
    at
}

fn take_string(bytes: &[u8], at: usize) -> (Vec<u8>, usize) {
    let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (bytes[at + 4..at + 4 + size].to_vec(), at + 4 + size)
}

impl Fixture {
    fn new(rules: Rules) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let (private, library) = (base.join("private"), base.join("library"));
        fs::create_dir(&private).unwrap();
        fs::create_dir(&library).unwrap();
        let roots = Arc::new(SharedRoots::default());
        let mut fixture = Self {
            _temp: temp,
            origins: base.join("conversation-origins.jsonl"),
            private,
            library,
            session: Session::new(roots.clone()),
            roots,
            id: 0,
        };
        fixture.apply(rules, Vec::new());
        fixture
    }

    fn share(&self, rules: Rules) -> SharedDirectory {
        SharedDirectory {
            key: "conversations".into(),
            path: self.private.clone(),
            read_only: false,
            conversations: Some(ConversationView {
                library: self.library.clone(),
                rules,
                origin_log: self.origins.clone(),
                account: "Demo".into(),
            }),
        }
    }

    fn apply(&mut self, rules: Rules, mut others: Vec<SharedDirectory>) {
        others.push(self.share(rules));
        self.roots.replace(others).unwrap();
    }

    fn call(&mut self, kind: u8, data: Vec<u8>) -> Vec<u8> {
        self.id += 1;
        let mut packet = vec![kind];
        packet.extend_from_slice(&self.id.to_be_bytes());
        packet.extend(data);
        self.session.request(&packet).unwrap()
    }

    fn status(reply: &[u8]) -> u32 {
        assert_eq!(reply[0], 101, "expected a status reply: {reply:?}");
        u32::from_be_bytes(reply[5..9].try_into().unwrap())
    }

    fn open(&mut self, path: &str, flags: u32) -> Result<Vec<u8>, u32> {
        let mut data = fields(&[path.as_bytes()]);
        data.extend_from_slice(&flags.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        let reply = self.call(3, data);
        if reply[0] == 102 {
            Ok(take_string(&reply, 5).0)
        } else {
            Err(Self::status(&reply))
        }
    }

    fn read(&mut self, handle: &[u8]) -> Result<Vec<u8>, u32> {
        let mut data = fields(&[handle]);
        data.extend_from_slice(&0u64.to_be_bytes());
        data.extend_from_slice(&32_768u32.to_be_bytes());
        let reply = self.call(5, data);
        if reply[0] == 103 {
            Ok(take_string(&reply, 5).0)
        } else {
            Err(Self::status(&reply))
        }
    }

    fn write(&mut self, handle: &[u8], bytes: &[u8]) -> u32 {
        let mut data = fields(&[handle]);
        data.extend_from_slice(&0u64.to_be_bytes());
        string(&mut data, bytes);
        Self::status(&self.call(6, data))
    }

    fn close(&mut self, handle: &[u8]) {
        assert_eq!(Self::status(&self.call(4, fields(&[handle]))), 0);
    }

    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, u32> {
        let handle = self.open(path, 1)?;
        let bytes = self.read(&handle);
        self.close(&handle);
        bytes
    }

    fn create(&mut self, path: &str, bytes: &[u8]) -> u32 {
        match self.open(path, 2 | 4 | 8) {
            Ok(handle) => {
                let status = self.write(&handle, bytes);
                self.close(&handle);
                status
            }
            Err(status) => status,
        }
    }

    fn list(&mut self, path: &str) -> Vec<String> {
        let reply = self.call(11, fields(&[path.as_bytes()]));
        assert_eq!(reply[0], 102, "opendir failed: {reply:?}");
        let handle = take_string(&reply, 5).0;
        let mut names = Vec::new();
        loop {
            let reply = self.call(12, fields(&[&handle]));
            if reply[0] == 101 {
                assert_eq!(Self::status(&reply), 1);
                break;
            }
            let count = u32::from_be_bytes(reply[5..9].try_into().unwrap());
            let mut at = 9;
            for _ in 0..count {
                let (name, next) = take_string(&reply, at);
                let (_, next) = take_string(&reply, next);
                at = skip_attrs(&reply, next);
                names.push(String::from_utf8(name).unwrap());
            }
        }
        self.close(&handle);
        names.sort();
        names
    }

    fn path_call(&mut self, kind: u8, path: &str) -> u32 {
        let mut data = fields(&[path.as_bytes()]);
        if kind == 14 {
            data.extend_from_slice(&0u32.to_be_bytes());
        }
        Self::status(&self.call(kind, data))
    }

    fn mkdir(&mut self, path: &str) -> u32 {
        self.path_call(14, path)
    }

    fn remove(&mut self, path: &str) -> u32 {
        self.path_call(13, path)
    }

    fn rmdir(&mut self, path: &str) -> u32 {
        self.path_call(15, path)
    }

    fn stat(&mut self, path: &str) -> u32 {
        let reply = self.call(17, fields(&[path.as_bytes()]));
        if reply[0] == 105 {
            0
        } else {
            Self::status(&reply)
        }
    }

    fn rename(&mut self, old: &str, new: &str, replace: bool) -> u32 {
        let reply = if replace {
            self.call(
                200,
                fields(&[b"posix-rename@openssh.com", old.as_bytes(), new.as_bytes()]),
            )
        } else {
            self.call(18, fields(&[old.as_bytes(), new.as_bytes()]))
        };
        Self::status(&reply)
    }

    fn origins(&self) -> Vec<Origin> {
        fs::read_to_string(&self.origins)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

fn view(name: &str) -> String {
    format!("/conversations/{name}")
}

#[test]
fn first_level_names_route_to_the_library_or_the_account_folder() {
    let mut fixture = Fixture::new(mac(&[APP]));
    let project = fixture.library.join(APP_KEY);
    transcript(&project, &format!("{SESSION}.jsonl"), APP);
    fs::create_dir(fixture.private.join("-tmp-scratch")).unwrap();
    fs::write(fixture.private.join("-tmp-scratch/notes"), b"own").unwrap();

    let record = fixture
        .read_file(&view(&format!("{APP_KEY}/{SESSION}.jsonl")))
        .unwrap();
    assert!(String::from_utf8(record).unwrap().contains(APP));
    assert_eq!(
        fixture.read_file(&view("-tmp-scratch/notes")).unwrap(),
        b"own"
    );

    assert_eq!(
        fixture.create(&view(&format!("{APP_KEY}/title.json")), b"t"),
        0
    );
    assert_eq!(fs::read(project.join("title.json")).unwrap(), b"t");
    assert!(!fixture.private.join(APP_KEY).exists());
    assert_eq!(fixture.create(&view("-tmp-scratch/more"), b"m"), 0);
    assert_eq!(
        fs::read(fixture.private.join("-tmp-scratch/more")).unwrap(),
        b"m"
    );
}

#[test]
fn listing_merges_both_folders_and_the_library_wins_a_clash() {
    let mut fixture = Fixture::new(mac(&[APP]));
    transcript(
        &fixture.library.join(APP_KEY),
        &format!("{SESSION}.jsonl"),
        APP,
    );
    transcript(
        &fixture.library.join("-Users-me-elsewhere"),
        &format!("{SESSION}.jsonl"),
        "/Users/me/elsewhere",
    );
    fs::create_dir(fixture.private.join(APP_KEY)).unwrap();
    fs::write(fixture.private.join(APP_KEY).join("stale"), b"old").unwrap();
    fs::create_dir(fixture.private.join("-tmp-scratch")).unwrap();

    assert_eq!(
        fixture.list("/conversations"),
        vec![APP_KEY.to_owned(), "-tmp-scratch".to_owned()]
    );
    assert_eq!(
        fixture.list(&view(APP_KEY)),
        vec![format!("{SESSION}.jsonl")]
    );
    assert_eq!(fixture.stat(&view(&format!("{APP_KEY}/stale"))), 2);
}

#[test]
fn a_disk_location_is_hidden_on_both_sides() {
    let mut fixture = Fixture::new(mac(&[APP]));
    let project = fixture.library.join(APP_KEY);
    transcript(&project, &format!("{SESSION}.jsonl"), APP);
    let name = "Claude Manager Linux";
    for side in [&project, &fixture.private] {
        fs::create_dir_all(side.join(name).join("account")).unwrap();
    }
    for location in [view(name), view(&format!("{APP_KEY}/{name}"))] {
        assert_eq!(fixture.stat(&location), 2, "{location}");
        assert_eq!(fixture.stat(&format!("{location}/account")), 2);
        assert_eq!(fixture.mkdir(&location), 3, "{location}");
        assert_eq!(fixture.rename(&location, &view("moved"), false), 3);
    }
    assert_eq!(fixture.list("/conversations"), vec![APP_KEY.to_owned()]);
    assert_eq!(
        fixture.list(&view(APP_KEY)),
        vec![format!("{SESSION}.jsonl")]
    );
    assert_eq!(fixture.mkdir(&view(&format!("{APP_KEY}/other"))), 0);
}

#[test]
fn a_library_inside_a_disk_location_counts_as_missing() {
    let mut fixture = Fixture::new(mac(&[APP]));
    fixture.library = fixture.library.join("Claude Manager Linux/projects");
    let project = fixture.library.join(APP_KEY);
    transcript(&project, &format!("{SESSION}.jsonl"), APP);
    fixture.apply(mac(&[APP]), Vec::new());
    assert!(fixture.list("/conversations").is_empty());
    assert_eq!(fixture.stat(&view(APP_KEY)), 2);
    assert_eq!(fixture.mkdir(&view(&format!("{APP_KEY}/new"))), 2);
    assert!(!project.join("new").exists());
    assert_eq!(fixture.mkdir(&view("-tmp-scratch")), 0);
}

#[test]
fn a_sibling_folder_with_the_same_code_stays_hidden() {
    let shared = "/Users/me/a/b-c";
    let mut fixture = Fixture::new(mac(&[shared]));
    let key = "-Users-me-a-b-c";
    let sibling = fixture.library.join(key);
    transcript(&sibling, &format!("{SESSION}.jsonl"), "/Users/me/a/b/c");

    assert!(fixture.list("/conversations").is_empty());
    assert_eq!(fixture.stat(&view(&format!("{key}/{SESSION}.jsonl"))), 2);
    assert_eq!(fixture.mkdir(&view(key)), 0);
    assert!(fixture.private.join(key).is_dir());
    assert_eq!(
        fixture.create(&view(&format!("{key}/{OTHER_SESSION}.jsonl")), b"{}\n"),
        0
    );
    assert!(
        fixture
            .private
            .join(key)
            .join(format!("{OTHER_SESSION}.jsonl"))
            .is_file()
    );
    assert!(!sibling.join(format!("{OTHER_SESSION}.jsonl")).exists());
    assert!(fixture.origins().is_empty());
}

#[test]
fn windows_project_names_are_translated_both_ways() {
    let mut fixture = Fixture::new(Rules::new(vec![Folder::new(
        "/mnt/cm-host/c/Users/me/app",
        "C:\\Users\\me\\app",
    )]));
    transcript(
        &fixture.library.join("C--Users-me-app"),
        &format!("{SESSION}.jsonl"),
        "C:\\Users\\me\\app",
    );
    transcript(
        &fixture.library.join("C--Users-me-app-src"),
        &format!("{SESSION}.jsonl"),
        "/mnt/cm-host/c/Users/me/app/src",
    );
    transcript(
        &fixture.library.join("C--Users-me-apple"),
        &format!("{SESSION}.jsonl"),
        "C:\\Users\\me\\apple",
    );

    assert_eq!(
        fixture.list("/conversations"),
        vec![
            "-mnt-cm-host-c-Users-me-app".to_owned(),
            "-mnt-cm-host-c-Users-me-app-src".to_owned(),
        ]
    );
    let record = fixture
        .read_file(&view(&format!(
            "-mnt-cm-host-c-Users-me-app/{SESSION}.jsonl"
        )))
        .unwrap();
    assert!(
        String::from_utf8(record)
            .unwrap()
            .contains(r#""cwd":"C:\\Users\\me\\app""#)
    );

    let started = view(&format!(
        "-mnt-cm-host-c-Users-me-app/{OTHER_SESSION}.jsonl"
    ));
    assert_eq!(fixture.create(&started, b"{}\n"), 0);
    assert!(
        fixture
            .library
            .join("C--Users-me-app")
            .join(format!("{OTHER_SESSION}.jsonl"))
            .is_file()
    );
    let origins = fixture.origins();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].project, "C--Users-me-app");
}

#[cfg(unix)]
#[test]
fn a_new_project_folder_is_created_in_the_library() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    fs::create_dir_all(base.join("app/src")).unwrap();
    let app = base.join("app").to_str().unwrap().to_owned();
    let key = cm_conversations::project_key(&app);
    let mut fixture = Fixture::new(mac(&[&app]));
    let name = format!("{key}-src");
    assert_eq!(fixture.mkdir(&view(&name)), 0);
    assert!(fixture.library.join(&name).is_dir());
    assert!(!fixture.private.join(&name).exists());
    assert_eq!(fixture.list("/conversations"), vec![name.clone()]);
    assert_eq!(fixture.mkdir(&view(&format!("{name}/memory"))), 0);
    assert!(fixture.library.join(&name).join("memory").is_dir());

    assert_eq!(fixture.mkdir(&view("-tmp-scratch")), 0);
    assert!(fixture.private.join("-tmp-scratch").is_dir());
    assert_eq!(fixture.create(&view(&format!("{key}-file")), b"x"), 3);
    assert_eq!(fixture.mkdir(&view(&name)), 4);
    assert!(!fixture.private.join(&name).exists());
}

#[test]
fn conversation_records_in_the_library_cannot_be_removed_or_replaced() {
    let mut fixture = Fixture::new(mac(&[APP]));
    let project = fixture.library.join(APP_KEY);
    transcript(&project, &format!("{SESSION}.jsonl"), APP);
    transcript(&project, &format!("{OTHER_SESSION}.jsonl"), APP);
    transcript(
        &project.join(SESSION).join("subagents"),
        "agent-1.jsonl",
        APP,
    );
    fs::write(project.join(SESSION).join("custom-title.json"), b"{}").unwrap();
    fs::create_dir_all(project.join("memory")).unwrap();
    fs::write(project.join("memory/MEMORY.md"), b"notes").unwrap();
    transcript(
        &fixture.library.join(format!("{APP_KEY}-other")),
        &format!("{SESSION}.jsonl"),
        &format!("{APP}/other"),
    );
    let record = view(&format!("{APP_KEY}/{SESSION}.jsonl"));
    let other = view(&format!("{APP_KEY}/{OTHER_SESSION}.jsonl"));

    assert_eq!(fixture.remove(&record), 3);
    assert_eq!(
        fixture.remove(&view(&format!(
            "{APP_KEY}/{SESSION}/subagents/agent-1.jsonl"
        ))),
        3
    );
    assert_eq!(
        fixture.rename(&record, &view(&format!("{APP_KEY}/moved")), false),
        3
    );
    assert_eq!(fixture.rename(&other, &record, true), 3);
    assert_eq!(
        fixture.rename(&view(&format!("{APP_KEY}/memory/MEMORY.md")), &record, true),
        3
    );
    assert_eq!(fixture.rmdir(&view(&format!("{APP_KEY}-other"))), 3);
    assert_eq!(fixture.remove(&view(APP_KEY)), 3);
    assert_eq!(
        fixture.rename(&view(APP_KEY), &view("-tmp-taken"), false),
        3
    );
    assert!(project.join(format!("{SESSION}.jsonl")).is_file());
    assert!(project.join(format!("{OTHER_SESSION}.jsonl")).is_file());
    assert!(fixture.library.join(format!("{APP_KEY}-other")).is_dir());

    let link = fields(&[view(&format!("{APP_KEY}/link")).as_bytes(), b"memory"]);
    assert_eq!(Fixture::status(&fixture.call(20, link)), 3);

    assert_eq!(
        fixture.remove(&view(&format!("{APP_KEY}/{SESSION}/custom-title.json"))),
        0
    );
    assert_eq!(
        fixture.rename(
            &view(&format!("{APP_KEY}/memory/MEMORY.md")),
            &view(&format!("{APP_KEY}/memory/OLD.md")),
            false
        ),
        0
    );
    assert_eq!(
        fixture.remove(&view(&format!("{APP_KEY}/memory/OLD.md"))),
        0
    );
    assert_eq!(fixture.rmdir(&view(&format!("{APP_KEY}/memory"))), 0);

    fs::create_dir(fixture.private.join("-tmp-scratch")).unwrap();
    fs::write(fixture.private.join("-tmp-scratch/x.jsonl"), b"{}").unwrap();
    assert_eq!(
        fixture.rename(
            &view("-tmp-scratch/x.jsonl"),
            &view(&format!("{APP_KEY}/x.jsonl")),
            false
        ),
        3,
        "renames never cross between the two folders"
    );
    assert_eq!(
        fixture.rename(&view("-tmp-scratch"), &view("-tmp-other"), false),
        0
    );
    assert_eq!(fixture.remove(&view("-tmp-other/x.jsonl")), 0);
    assert_eq!(fixture.rmdir(&view("-tmp-other")), 0);
}

#[test]
fn starting_a_conversation_in_the_library_records_its_origin() {
    let mut fixture = Fixture::new(mac(&[APP]));
    transcript(&fixture.library.join(APP_KEY), "seed.jsonl", APP);
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;

    let record = view(&format!("{APP_KEY}/{SESSION}.jsonl"));
    assert_eq!(fixture.create(&record, b"{\"type\":\"user\"}\n"), 0);
    assert_eq!(fixture.create(&record, b"{\"type\":\"assistant\"}\n"), 0);
    assert_eq!(
        fixture.create(&view(&format!("{APP_KEY}/notes.jsonl")), b"{}\n"),
        0
    );
    assert_eq!(fixture.mkdir(&view(&format!("{APP_KEY}/{SESSION}"))), 0);
    assert_eq!(
        fixture.mkdir(&view(&format!("{APP_KEY}/{SESSION}/subagents"))),
        0
    );
    assert_eq!(
        fixture.create(
            &view(&format!(
                "{APP_KEY}/{SESSION}/subagents/{OTHER_SESSION}.jsonl"
            )),
            b"{}\n"
        ),
        0
    );
    assert_eq!(fixture.mkdir(&view("-tmp-scratch")), 0);
    assert_eq!(
        fixture.create(
            &view(&format!("-tmp-scratch/{OTHER_SESSION}.jsonl")),
            b"{}\n"
        ),
        0
    );

    let origins = fixture.origins();
    assert_eq!(origins.len(), 1, "{origins:?}");
    assert_eq!(origins[0].session, SESSION);
    assert_eq!(origins[0].project, APP_KEY);
    assert_eq!(origins[0].account, "Demo");
    assert!(origins[0].at >= before);
}

#[test]
fn a_rules_change_keeps_handles_and_takes_unshared_folders_out_of_the_library() {
    let lib = "/Users/me/work/lib";
    let lib_key = "-Users-me-work-lib";
    let mut fixture = Fixture::new(mac(&[APP, lib]));
    transcript(
        &fixture.library.join(APP_KEY),
        &format!("{SESSION}.jsonl"),
        APP,
    );
    transcript(
        &fixture.library.join(lib_key),
        &format!("{SESSION}.jsonl"),
        lib,
    );
    let elsewhere = fixture.library.join("-Users-me-work-tool");
    transcript(&elsewhere, &format!("{SESSION}.jsonl"), "/Users/me/other");

    let kept = fixture
        .open(&view(&format!("{APP_KEY}/{SESSION}.jsonl")), 1 | 2)
        .unwrap();
    let dropped = fixture
        .open(&view(&format!("{lib_key}/{SESSION}.jsonl")), 1)
        .unwrap();
    assert_eq!(fixture.list("/conversations"), vec![APP_KEY, lib_key]);

    // The tool folder's record now says it belongs, but its earlier verdict was cached.
    fixture.apply(mac(&[APP, lib, "/Users/me/work/tool"]), Vec::new());
    assert!(
        !fixture
            .list("/conversations")
            .contains(&"-Users-me-work-tool".to_owned())
    );
    transcript(
        &elsewhere,
        &format!("{SESSION}.jsonl"),
        "/Users/me/work/tool",
    );

    let plain = fixture._temp.path().canonicalize().unwrap().join("plain");
    fs::create_dir(&plain).unwrap();
    fixture.apply(
        mac(&[APP, "/Users/me/work/tool"]),
        vec![SharedDirectory {
            key: "plain".into(),
            path: plain,
            read_only: false,
            conversations: None,
        }],
    );
    assert!(
        String::from_utf8(fixture.read(&kept).unwrap())
            .unwrap()
            .contains(APP)
    );
    assert_eq!(fixture.write(&kept, b"{"), 0);
    assert_eq!(fixture.read(&dropped), Err(3));
    assert_eq!(
        fixture.stat(&view(&format!("{lib_key}/{SESSION}.jsonl"))),
        2
    );
    assert_eq!(
        fixture.list("/conversations"),
        vec![APP_KEY, "-Users-me-work-tool"]
    );
    assert_eq!(fixture.mkdir(&view(lib_key)), 0);
    assert!(fixture.private.join(lib_key).is_dir());

    let mut moved = fixture.share(mac(&[APP]));
    moved.conversations.as_mut().unwrap().library = fixture.private.clone();
    fixture.roots.replace(vec![moved]).unwrap();
    assert_eq!(fixture.read(&kept), Err(3), "a new library is a new share");
}

/// The library on real disks: `work/app` is shared, and `link` leads to `work`.
#[cfg(target_os = "macos")]
mod links {
    use std::os::unix::fs::symlink;

    use cm_conversations::project_key;

    use super::*;

    struct Disk {
        fixture: Fixture,
        base: PathBuf,
        _temp: tempfile::TempDir,
    }

    impl Disk {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            for folder in ["work/app/src", "work/app-old"] {
                fs::create_dir_all(base.join(folder)).unwrap();
            }
            symlink(base.join("work"), base.join("link")).unwrap();
            let shared = base.join("work/app");
            Self {
                fixture: Fixture::new(mac(&[shared.to_str().unwrap()])),
                base,
                _temp: temp,
            }
        }

        fn path(&self, at: &str) -> String {
            self.base.join(at).to_str().unwrap().to_owned()
        }

        fn project(&self, named: &str, cwd: &str) -> String {
            let project = project_key(&self.path(named));
            let folder = self.fixture.library.join(&project);
            transcript(&folder, &format!("{SESSION}.jsonl"), &self.path(cwd));
            project
        }

        fn is_shown(&mut self, project: &str) -> bool {
            let record = format!("/conversations/{project}/{SESSION}.jsonl");
            self.fixture.open(&record, 1).is_ok()
        }
    }

    #[test]
    fn a_conversation_started_through_a_link_is_shown_unless_the_account_has_the_folder() {
        let mut disk = Disk::new();
        let whole = disk.project("work/app", "link/app");
        let part = disk.project("work/app/src", "link/app/src");
        fs::create_dir(disk.fixture.private.join(&part)).unwrap();
        assert!(disk.is_shown(&whole));
        assert!(!disk.is_shown(&part), "its own folder stays");
        fs::remove_dir(disk.fixture.private.join(&part)).unwrap();
        assert!(disk.is_shown(&part));
    }

    /// `work/app-old` and `work/app/old` make the same code.
    #[test]
    fn a_folder_that_may_be_someone_elses_is_the_accounts_own() {
        let mut disk = Disk::new();
        let code = project_key(&disk.path("work/app-old"));
        assert_eq!(disk.fixture.mkdir(&view(&code)), 0);
        assert!(disk.fixture.private.join(&code).is_dir());
        assert!(!disk.fixture.library.join(&code).exists());
        // Nor is one the library has shown before its conversations say whose it is.
        fs::remove_dir(disk.fixture.private.join(&code)).unwrap();
        fs::create_dir_all(disk.fixture.library.join(&code).join("memory")).unwrap();
        let told = project_key(&disk.path("work/app/src"));
        fs::create_dir_all(disk.fixture.library.join(&told).join("memory")).unwrap();
        assert_eq!(disk.fixture.list("/conversations"), vec![told]);
        assert_eq!(disk.fixture.mkdir(&view(&code)), 0);
        assert!(disk.fixture.private.join(&code).is_dir());
    }

    #[test]
    fn every_record_counts_and_handles_go_with_the_folder() {
        let mut disk = Disk::new();
        let code = disk.project("work/app/src", "work/app/src");
        let folder = disk.fixture.library.join(&code);
        for index in 0..40 {
            let record = format!("{index:08x}-4f50-4a6b-8c7d-9e0f1a2b3c4d.jsonl");
            transcript(&folder, &record, &disk.path("work/app/src"));
        }
        let mine = format!("/conversations/{code}/note");
        assert_eq!(disk.fixture.create(&mine, b"mine"), 0);
        let held = disk.fixture.open(&mine, 1 | 2).unwrap();
        assert_eq!(disk.fixture.read(&held).unwrap(), b"mine");

        let late = format!("{OTHER_SESSION}.jsonl");
        transcript(&folder, &late, &disk.path("work/app-src"));
        fs::create_dir(disk.base.join("work/app-src")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert_eq!(disk.fixture.read(&held), Err(3));
        assert_eq!(disk.fixture.write(&held, b"x"), 3);
        assert!(!disk.is_shown(&code));
        assert!(disk.fixture.list("/conversations").is_empty());
    }

    #[test]
    fn what_is_elsewhere_or_away_stays_hidden() {
        let mut disk = Disk::new();
        let old = disk.project("work/app-old", "work/app-old");
        let through = disk.project("work/app/x", "link/app-old");
        let away = disk.project("work/app/y", "volume/app");
        for project in [&old, &through, &away] {
            assert!(!disk.is_shown(project), "{project}");
        }
    }
}
