//! Two accounts whose shared folders make the same project codes: neither reaches, nor prepares,
//! what is the other's.

use std::sync::Arc;

use cm_conversations::project_key;

use super::*;

/// A computer with one library, and accounts on it.
struct Computer {
    base: PathBuf,
    _guard: tempfile::TempDir,
}

struct Account {
    tree: Arc<SharedTree>,
    root: NodeId,
    own: PathBuf,
}

impl Computer {
    fn new(folders: &[&str]) -> Self {
        let guard = tempfile::tempdir().expect("temporary folder");
        let base = fs::canonicalize(guard.path()).expect("canonical path");
        fs::create_dir(base.join("library")).expect("mkdir");
        let computer = Self {
            base,
            _guard: guard,
        };
        for folder in folders {
            computer.folder(folder);
        }
        computer
    }

    fn folder(&self, at: &str) {
        fs::create_dir_all(self.base.join(at)).expect("mkdir");
    }

    fn path(&self, at: &str) -> String {
        let path = self.base.join(at);
        path.to_str().expect("a plain path").to_owned()
    }

    fn code(&self, at: &str) -> String {
        project_key(&self.path(at))
    }

    fn library(&self, at: &str) -> PathBuf {
        self.base.join("library").join(at)
    }

    fn account(&self, called: &str, folders: &[&str]) -> Account {
        let own = self.base.join(called).join("own");
        fs::create_dir_all(&own).expect("mkdir");
        let folders: Vec<String> = folders.iter().map(|at| self.path(at)).collect();
        let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
        let mut share = view_share(&self.base, "library", &folders);
        share.path = own.clone();
        let tree = SharedTree::with_limits(OWNER, LIMITS);
        tree.replace(vec![share]).expect("replace");
        let root = tree.lookup(ROOT_NODE, name(KEY)).expect("view root");
        Account {
            tree,
            root: root.node,
            own,
        }
    }

    /// What a Claude Code on this computer, or an account's, writes for a conversation in `cwd`.
    fn record(&self, code: &str, session: &str, cwd: &str) -> PathBuf {
        let folder = self.library(code);
        fs::create_dir_all(&folder).expect("mkdir");
        let record = folder.join(format!("{session}.jsonl"));
        write_record(&record, &self.path(cwd));
        record
    }
}

impl Account {
    fn sees(&self, code: &str) -> Option<NodeId> {
        self.tree
            .lookup(self.root, name(code))
            .ok()
            .map(|entry| entry.node)
    }

    fn make(&self, code: &str) -> NodeId {
        let made = self.tree.make_directory(self.root, name(code), 0o755, 0);
        made.expect("mkdir").node
    }

    fn put(&self, folder: NodeId, file: &str) {
        let flags = OFlag::O_RDWR;
        let made = self.tree.create(folder, name(file), flags, 0o644, 0);
        self.tree.release(made.expect("create").1).expect("release");
    }
}

#[test]
fn a_folder_that_may_be_someone_elses_is_not_made_in_the_library() {
    let computer = Computer::new(&["x/app", "x/app-backend"]);
    let a = computer.account("a", &["x/app"]);
    let b = computer.account("b", &["x/app-backend"]);
    let code = computer.code("x/app-backend");

    let trap = a.make(&code);
    a.put(trap, "MEMORY.md");
    assert!(a.own.join(&code).join("MEMORY.md").exists());
    assert!(!computer.library(&code).exists());

    // Its owner's first conversation is everyone's who shares that folder.
    let mine = b.make(&code);
    b.put(mine, "mine.txt");
    assert!(computer.library(&code).join("mine.txt").exists());
    let record = computer.record(&code, SESSION, "x/app-backend");
    assert!(record.exists());
    assert_eq!(b.sees(&code), Some(mine));
    let seen = a.sees(&code).expect("its own");
    assert_eq!(seen, trap);
}

#[test]
fn a_code_two_folders_have_is_kept_apart() {
    let computer = Computer::new(&["x/app/backend", "x/app-backend"]);
    let a = computer.account("a", &["x/app"]);
    let b = computer.account("b", &["x/app-backend"]);
    let code = computer.code("x/app-backend");
    for account in [&a, &b] {
        account.make(&code);
        assert!(account.own.join(&code).is_dir());
    }
    assert!(!computer.library(&code).exists());
}

#[test]
fn a_folder_without_conversations_is_shown_only_to_whom_its_code_tells() {
    let computer = Computer::new(&["x/app", "x/app-backend"]);
    let a = computer.account("a", &["x/app"]);
    let b = computer.account("b", &["x/app-backend"]);
    let code = computer.code("x/app-backend");
    fs::create_dir_all(computer.library(&format!("{code}/memory"))).expect("mkdir");
    assert!(a.sees(&code).is_none());
    assert!(b.sees(&code).is_some());
    // A record that does not say where it started proves nothing.
    let silent = computer.library(&code).join(format!("{SESSION}.jsonl"));
    fs::write(silent, b"{\"type\":\"summary\"}\n").expect("write");
    assert!(a.sees(&code).is_none());
    assert!(b.sees(&code).is_some());
    // One that does makes it theirs alone.
    computer.record(&code, SESSION, "x/app-backend");
    assert!(a.sees(&code).is_none());
    assert!(b.sees(&code).is_some());
}

/// The folder is the account's while it is made, and becomes a sibling's that is made later.
#[test]
fn an_account_loses_what_turns_out_to_be_someone_elses() {
    let computer = Computer::new(&["x/app/backend"]);
    let a = computer.account("a", &["x/app"]);
    let code = computer.code("x/app/backend");
    let made = a.make(&code);
    assert!(computer.library(&code).is_dir());
    let memory = a
        .tree
        .make_directory(made, name("memory"), 0o755, 0)
        .expect("mkdir")
        .node;
    assert_eq!(a.tree.require_shown(memory), Ok(()));

    computer.folder("x/app-backend");
    let record = computer.record(&code, SESSION, "x/app-backend");
    let opened = a.tree.lookup(made, name(&format!("{SESSION}.jsonl")));
    let node = opened.expect("there").node;
    let fh = a.tree.open(node, OFlag::O_RDONLY).expect("open");
    let later = || std::thread::sleep(std::time::Duration::from_millis(150));
    later();
    // Whatever it still holds, through any request.
    assert_eq!(a.tree.require_shown(memory), Err(Errno::ESTALE));
    assert_eq!(a.tree.file_for_read(node, fh).map(drop), Err(Errno::ESTALE));
    assert_eq!(a.tree.get_attr(made, None).map(drop), Err(Errno::ESTALE));
    assert!(a.sees(&code).is_none());
    assert!(record.exists());
}

#[test]
fn one_late_record_from_elsewhere_hides_any_number_that_fit() {
    let computer = Computer::new(&["x/app/backend", "x/app-backend"]);
    let a = computer.account("a", &["x/app"]);
    let code = computer.code("x/app/backend");
    for index in 0..500 {
        let session = format!("{index:08x}-4f50-4a6b-8c7d-9e0f1a2b3c4d");
        computer.record(&code, &session, "x/app/backend");
    }
    assert!(a.sees(&code).is_some());
    computer.record(&code, NEW_SESSION, "x/app-backend");
    assert!(a.sees(&code).is_none());
}

#[test]
fn a_record_is_followed_until_it_says_where_it_started() {
    let computer = Computer::new(&["x/app/backend"]);
    let a = computer.account("a", &["x/app"]);
    let code = computer.code("x/app/backend");
    let record = computer.record(&code, SESSION, "x/app/backend");
    fs::write(&record, b"{\"type\":\"summary\"}\n").expect("write");
    assert!(a.sees(&code).is_some());
    // Grown in place: the folder itself does not change.
    write_record(&record, &computer.path("x/app-backend"));
    assert!(a.sees(&code).is_none());
}

#[test]
fn a_record_that_cannot_be_read_hides_the_folder() {
    use std::os::unix::fs::PermissionsExt;

    let computer = Computer::new(&["x/app/backend"]);
    let a = computer.account("a", &["x/app"]);
    let code = computer.code("x/app/backend");
    computer.record(&code, SESSION, "x/app/backend");
    assert!(a.sees(&code).is_some());
    let closed = computer.record(&code, NEW_SESSION, "x/app/backend");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).expect("chmod");
    assert!(a.sees(&code).is_none());
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o600)).expect("chmod");
    fs::write(computer.library(&code).join("touched"), b"").expect("write");
    assert!(a.sees(&code).is_some());
}

/// A conversation that begins with a pasted picture says where it started past the first line.
#[test]
fn a_record_that_says_it_late_is_read_on() {
    let computer = Computer::new(&["x/app/backend", "x/app-backend"]);
    let a = computer.account("a", &["x/app"]);
    let b = computer.account("b", &["x/app-backend"]);
    let code = computer.code("x/app/backend");
    let record = computer.record(&code, SESSION, "x/app-backend");
    let picture = "A".repeat(700 << 10);
    let cwd = computer.path("x/app-backend");
    let line = format!("{{\"message\":\"{picture}\",\"cwd\":\"{cwd}\"}}\n");
    fs::write(record, line).expect("write");
    assert!(a.sees(&code).is_none());
    assert!(b.sees(&code).is_some());
    // Past what is read, nothing tells.
    let endless = computer.record(&code, SESSION, "x/app-backend");
    let picture = "A".repeat(17 << 20);
    let line = format!("{{\"message\":\"{picture}\",\"cwd\":\"{cwd}\"}}\n");
    fs::write(endless, line).expect("write");
    fs::write(computer.library(&code).join("touched"), b"").expect("write");
    assert!(a.sees(&code).is_none() && b.sees(&code).is_none());
}

#[test]
fn a_new_project_is_everyones_who_shares_its_folder_at_once() {
    let computer = Computer::new(&["work/app/api", "work/app-old"]);
    let a = computer.account("a", &["work"]);
    let b = computer.account("b", &["work/app"]);
    let code = computer.code("work/app/api");
    let made = a.make(&code);
    assert!(computer.library(&code).is_dir());
    // Before anything is said in it, and after.
    let seen = b.sees(&code).expect("shown");
    b.put(seen, &format!("{NEW_SESSION}.jsonl"));
    a.put(made, &format!("{SESSION}.jsonl"));
    computer.record(&code, SESSION, "work/app/api");
    assert_eq!(b.sees(&code), Some(seen));
    assert_eq!(a.sees(&code), Some(made));
    let record = b.tree.lookup(seen, name(&format!("{SESSION}.jsonl")));
    assert!(record.is_ok());
    // So is one this computer made and whose conversations are long gone.
    let root = computer.code("work/app");
    fs::create_dir_all(computer.library(&format!("{root}/memory"))).expect("mkdir");
    assert!(a.sees(&root).is_some() && b.sees(&root).is_some());
}

/// While a code told nothing, conversations went to the account's own folder; they stay seen.
#[test]
fn a_folder_without_conversations_never_hides_the_accounts_own() {
    let computer = Computer::new(&["x/app/backend", "x/app-backend"]);
    let a = computer.account("a", &["x/app"]);
    let code = computer.code("x/app/backend");
    let own = a.make(&code);
    fs::create_dir_all(computer.library(&format!("{code}/memory"))).expect("mkdir");
    fs::remove_dir(computer.base.join("x/app-backend")).expect("remove");
    assert_eq!(a.sees(&code), Some(own));
    let b = computer.account("b", &["x/app"]);
    assert!(b.sees(&code).is_some(), "one without its own sees it");
    let made = b.tree.make_directory(b.root, name(&code), 0o755, 0);
    assert_eq!(made.map(drop), Err(Errno::EEXIST));
}
