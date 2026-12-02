//! A conversation view's root: which side each name leads to, what a listing shows, and what the
//! library refuses.

mod belonging;
mod guard;
mod proof;
mod routing;
mod speed;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_conversations::{Folder, Origin, Rules};
use nix::errno::Errno;
use nix::fcntl::OFlag;

use super::{
    Conversations, DirItem, DirSink, Limits, Name, NodeId, Owner, ROOT_NODE, RenameMode, Share,
    SharedTree,
};

const OWNER: Owner = Owner { uid: 1, gid: 2 };
const LIMITS: Limits = Limits {
    nodes: 1 << 20,
    fd_cache: 2,
    handles: 1 << 10,
    handle_fds: 1 << 10,
    snapshot_bytes: 1 << 20,
    total_snapshot_bytes: 1 << 24,
};
const KEY: &str = "conversations";
const SESSION: &str = "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d";
const NEW_SESSION: &str = "7a6b5c4d-3e2f-4a1b-9c8d-7e6f5a4b3c2d";

struct Fixture {
    tree: Arc<SharedTree>,
    base: PathBuf,
    root: NodeId,
    _guard: tempfile::TempDir,
}

impl Fixture {
    fn new(folders: &[&str]) -> Self {
        let guard = tempfile::tempdir().expect("temporary folder");
        let base = fs::canonicalize(guard.path()).expect("canonical path");
        for side in ["own", "library", "other-library"] {
            fs::create_dir(base.join(side)).expect("mkdir");
        }
        let tree = SharedTree::with_limits(OWNER, LIMITS);
        tree.replace(vec![view_share(&base, "library", folders)])
            .expect("replace");
        let root = tree.lookup(ROOT_NODE, name(KEY)).expect("view root").node;
        Self {
            tree,
            base,
            root,
            _guard: guard,
        }
    }

    fn own(&self, path: &str) -> PathBuf {
        self.base.join("own").join(path)
    }

    fn library(&self, path: &str) -> PathBuf {
        self.base.join("library").join(path)
    }

    /// A library project folder with one conversation started in `cwd`.
    fn library_project(&self, project: &str, cwd: &str) {
        fs::create_dir(self.library(project)).expect("mkdir");
        write_record(&self.library(project).join(format!("{SESSION}.jsonl")), cwd);
    }

    fn lookup(&self, parent: NodeId, text: &str) -> Result<NodeId, Errno> {
        self.tree.lookup(parent, name(text)).map(|entry| entry.node)
    }

    fn create(&self, parent: NodeId, text: &str) -> Result<(NodeId, u64), Errno> {
        self.tree
            .create(parent, name(text), OFlag::O_RDWR, 0o644, 0)
            .map(|(entry, fh)| (entry.node, fh))
    }

    fn touch(&self, parent: NodeId, text: &str) {
        let (node, fh) = self.create(parent, text).expect("create");
        self.tree.release(fh).expect("release");
        self.tree.forget(node, 1);
    }

    fn mkdir(&self, parent: NodeId, text: &str) -> Result<NodeId, Errno> {
        self.tree
            .make_directory(parent, name(text), 0o755, 0)
            .map(|entry| entry.node)
    }

    fn rename(&self, old: (NodeId, &str), new: (NodeId, &str), mode: RenameMode) -> Errno {
        match self
            .tree
            .rename(old.0, name(old.1), new.0, name(new.1), mode)
        {
            Ok(()) => Errno::UnknownErrno,
            Err(error) => error,
        }
    }

    /// The names of a directory, `.` and `..` left out, in order.
    fn list(&self, node: NodeId) -> Vec<String> {
        self.listing(node, false).names
    }

    fn listing(&self, node: NodeId, has_entries: bool) -> Listing {
        let fh = self.tree.open_directory(node).expect("opendir");
        let mut listing = Listing::default();
        self.tree
            .read_directory(node, fh, 0, has_entries, &mut listing)
            .expect("readdir");
        self.tree.release_directory(fh).expect("releasedir");
        listing.names.sort();
        listing
    }

    fn origin_lines(&self) -> Vec<Origin> {
        match fs::read_to_string(self.base.join("origins.jsonl")) {
            Ok(text) => text
                .lines()
                .map(|line| serde_json::from_str(line).expect("origin line"))
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

fn view_share(base: &Path, library: &str, folders: &[&str]) -> Share {
    Share {
        key: KEY.to_owned(),
        path: base.join("own"),
        read_only: false,
        conversations: Some(Conversations {
            library: base.join(library),
            rules: Rules::new(
                folders
                    .iter()
                    .map(|folder| Folder::new(folder, folder))
                    .collect(),
            ),
            origin_log: base.join("origins.jsonl"),
            account: "a-1".to_owned(),
        }),
    }
}

fn name(text: &str) -> Name<'_> {
    Name::new(text.as_bytes()).expect("valid name")
}

fn write_record(path: &Path, cwd: &str) {
    let summary = r#"{"type":"summary","summary":"no cwd here"}"#;
    let record = format!("{summary}\n{{\"type\":\"user\",\"cwd\":\"{cwd}\"}}\n");
    fs::write(path, record).expect("write record");
}

#[derive(Default)]
struct Listing {
    names: Vec<String>,
    nodes: Vec<(String, Option<NodeId>)>,
}

impl DirSink for Listing {
    fn fits(&self, _name_len: usize) -> bool {
        true
    }

    fn push(&mut self, item: DirItem<'_>) {
        let text = String::from_utf8_lossy(item.name).into_owned();
        if text == "." || text == ".." {
            return;
        }
        self.nodes
            .push((text.clone(), item.entry.map(|entry| entry.node)));
        self.names.push(text);
    }
}
