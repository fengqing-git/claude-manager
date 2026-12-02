//! What a guest still holds of a conversation folder that turns out to be someone else's.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use cm_conversations::{Folder, Rules, project_key};
use cm_virtiofs::tree::{Conversations, Share};
use support::{Entry, Fs, ROOT, SetAttrIn, TempFolder, linux, open};

const SESSION: &str = "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d";

/// An account that has `x/app`.
struct Account {
    base: TempFolder,
    guest: Fs,
    root: u64,
}

impl Account {
    fn new(folders: &[&str]) -> Self {
        let base = TempFolder::new();
        for folder in ["own", "library", "x/app"].iter().chain(folders) {
            fs::create_dir_all(base.join(folder)).expect("mkdir");
        }
        let shared = path(&base.join("x/app"));
        let guest = Fs::new();
        let share = Share {
            key: "conversations".to_owned(),
            path: base.join("own"),
            read_only: false,
            conversations: Some(Conversations {
                library: base.join("library"),
                rules: Rules::new(vec![Folder::new(&shared, &shared)]),
                origin_log: base.join("origins.jsonl"),
                account: "a".to_owned(),
            }),
        };
        guest.tree.replace(vec![share]).expect("replace");
        let root = guest.lookup(ROOT, "conversations").expect("LOOKUP").node;
        Self { base, guest, root }
    }

    fn code(&self, at: &str) -> String {
        project_key(&path(&self.base.join(at)))
    }

    fn library(&self, at: &str) -> PathBuf {
        self.base.join("library").join(at)
    }

    /// Makes the folder for a project at `at`.
    fn project(&self, at: &str) -> u64 {
        let made = self.guest.mkdir(self.root, &self.code(at), 0o755, 0);
        made.expect("MKDIR").node
    }
}

/// What the account has open in a folder for `x/app/backend`, which became `x/app-backend`'s,
/// and in one for `x/app/other`, which stays its own.
struct Held {
    account: Account,
    folder: u64,
    memory: u64,
    listing: u64,
    note: (Entry, u64),
    other: u64,
    moved: (Entry, u64),
}

impl Held {
    fn lost() -> Self {
        let account = Account::new(&["x/app/backend", "x/app/other"]);
        let guest = &account.guest;
        let folder = account.project("x/app/backend");
        let other = account.project("x/app/other");
        let memory = guest.mkdir(folder, "memory", 0o755, 0).expect("MKDIR").node;
        let note = guest.create(memory, "note").expect("CREATE");
        guest.write(note.0.node, note.1, 0, b"mine").expect("WRITE");
        let moved = guest.create(other, "moved").expect("CREATE");
        let listing = guest.open_dir(memory).expect("OPENDIR");

        // This computer's Claude Code starts in a new sibling whose code is the same.
        fs::create_dir(account.base.join("x/app-backend")).expect("mkdir");
        let cwd = path(&account.base.join("x/app-backend"));
        let record = format!("{}/{SESSION}.jsonl", account.code("x/app/backend"));
        let line = format!("{{\"cwd\":\"{cwd}\"}}\n");
        fs::write(account.library(&record), line).expect("write");
        sleep(Duration::from_millis(150));
        Self {
            folder,
            memory,
            listing,
            note,
            other,
            moved,
            account,
        }
    }
}

fn path(at: &Path) -> String {
    at.to_str().expect("a plain path").to_owned()
}

#[test]
fn every_request_into_a_folder_that_was_lost_is_refused() {
    let held = Held::lost();
    let guest = &held.account.guest;
    let code = held.account.code("x/app/backend");
    let (folder, memory) = (held.folder, held.memory);
    let (note, fh) = (held.note.0.node, held.note.1);
    let gone = Err(linux::ESTALE);
    assert_eq!(guest.read(note, fh, 0, 10).map(drop), gone);
    assert_eq!(guest.write(note, fh, 0, b"x").map(drop), gone);
    assert_eq!(
        guest.read_dir(memory, held.listing, 0, 4096).map(drop),
        gone
    );
    assert_eq!(guest.lookup(folder, "memory").map(drop), gone);
    assert_eq!(guest.get_attr(memory).map(drop), gone);
    assert_eq!(guest.set_attr(memory, SetAttrIn::default()).map(drop), gone);
    assert_eq!(guest.open(note, open::RDONLY).map(drop), gone);
    assert_eq!(guest.create(memory, "more").map(drop), gone);
    assert_eq!(guest.mkdir(folder, "more", 0o755, 0).map(drop), gone);
    assert_eq!(guest.unlink(memory, "note"), gone);
    let root = held.account.root;
    assert_eq!(guest.lookup(root, &code).map(drop), Err(linux::ENOENT));

    // The rest of the view goes on, and a folder by that name is the account's own.
    let (moved, moved_fh) = (held.moved.0.node, held.moved.1);
    assert_eq!(guest.write(moved, moved_fh, 0, b"x"), Ok(1));
    let own = held.account.project("x/app/backend");
    assert!(guest.create(own, "note").is_ok());
    let base = &held.account.base;
    assert!(base.join("own").join(&code).join("note").exists());
    let kept = held.account.library(&code).join("memory/note");
    assert_eq!(fs::read(kept).expect("read"), b"mine");
}

#[test]
fn nothing_is_moved_or_linked_into_or_out_of_a_folder_that_was_lost() {
    let held = Held::lost();
    let guest = &held.account.guest;
    let moving = guest.rename(held.other, "moved", held.memory, "moved");
    assert_eq!(moving, Err(linux::ESTALE));
    let code = held.account.code("x/app/backend");
    assert!(!held.account.library(&code).join("memory/moved").exists());

    let held = Held::lost();
    let guest = &held.account.guest;
    let moving = guest.rename(held.memory, "note", held.other, "note");
    assert_eq!(moving, Err(linux::ESTALE));

    let held = Held::lost();
    let guest = &held.account.guest;
    let linking = guest.link(held.note.0.node, held.other, "kept");
    assert_eq!(linking.map(drop), Err(linux::ESTALE));
    let other = held.account.code("x/app/other");
    assert!(!held.account.library(&other).join("kept").exists());
}

#[test]
fn a_folder_in_use_stays_while_its_conversations_fit() {
    let account = Account::new(&[]);
    let guest = &account.guest;
    let folder = account.project("x/app");
    let code = account.code("x/app");
    let record = format!("{SESSION}.jsonl");
    let (mine, fh) = guest.create(folder, &record).expect("CREATE");
    let line = format!("{{\"cwd\":\"{}\"}}\n", path(&account.base.join("x/app")));
    for round in 0..4_u64 {
        let offset = round * line.len() as u64;
        let written = guest.write(mine.node, fh, offset, line.as_bytes());
        assert_eq!(written, Ok(line.len() as u32));
        let theirs = format!("{round}b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4e.jsonl");
        fs::write(account.library(&code).join(theirs), &line).expect("write");
        sleep(Duration::from_millis(110));
        // The shared folder may go; what is written inside stays its own.
        if round == 2 {
            fs::remove_dir(account.base.join("x/app")).expect("remove");
        }
    }
    let found = guest.lookup(account.root, &code);
    assert_eq!(found.map(|entry| entry.node), Ok(folder));
}
