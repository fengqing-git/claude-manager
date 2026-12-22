use std::fs;

use tempfile::TempDir;

use super::*;

/// A data folder of an account that the database has. Its files are where a test puts them.
struct Data {
    dir: TempDir,
    id: InstanceId,
}

impl Data {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        for folder in ["instances", "trash"] {
            fs::create_dir(dir.path().join(folder)).unwrap();
        }
        let id = InstanceId::generate();
        Self { dir, id }
    }

    fn instances(&self) -> PathBuf {
        self.dir.path().join("instances")
    }

    fn folder(&self) -> PathBuf {
        self.instances().join(self.id.to_string())
    }

    /// Makes `trash/<name>` with `files` in it.
    fn trashed(&self, name: &str, files: &[&str]) -> PathBuf {
        let folder = self.dir.path().join("trash").join(name);
        fs::create_dir(&folder).unwrap();
        for file in files {
            fs::write(folder.join(file), file).unwrap();
        }
        folder
    }

    fn undo(&self) -> Vec<PathBuf> {
        undo_cut_short(
            &self.dir.path().join("trash"),
            &self.instances(),
            &[self.id],
        )
    }
}

#[test]
fn an_account_that_is_still_there_gets_its_files_back() {
    let data = Data::new();
    let trashed = data.trashed(&format!("{}-1", data.id), &["instance.json", "avatar.png"]);

    assert!(data.undo().is_empty());

    assert!(!trashed.exists());
    for file in ["instance.json", "avatar.png"] {
        assert!(data.folder().join(file).is_file(), "{file}");
    }
}

#[test]
fn nothing_else_goes_back() {
    let data = Data::new();
    let (id, deleted) = (data.id, InstanceId::generate());
    let others = [
        data.trashed(&format!("{deleted}-1"), &["instance.json"]),
        // The disk that a move left.
        data.trashed(&format!("{id}-1"), &["disk.img", "seed.img"]),
        data.trashed(&format!("{id}-copy"), &["instance.json"]),
        data.trashed("conversations-1", &["instance.json"]),
    ];

    assert!(data.undo().is_empty());

    assert!(others.iter().all(|folder| folder.is_dir()));
    assert!(!data.folder().exists());
}

#[test]
fn files_that_cannot_go_back_are_kept() {
    let data = Data::new();
    let trashed = data.trashed(&format!("{}-1", data.id), &["instance.json"]);
    fs::create_dir(data.folder()).unwrap();
    fs::write(data.folder().join("instance.json"), "newer").unwrap();

    assert_eq!(data.undo(), std::slice::from_ref(&trashed));

    assert!(trashed.join("instance.json").is_file());
    let newer = fs::read(data.folder().join("instance.json")).unwrap();
    assert_eq!(newer, b"newer");
}

#[test]
fn erasing_leaves_nothing() {
    let data = Data::new();
    let trashed = data.trashed(&format!("{}-1", data.id), &["instance.json", "disk.img"]);
    erase_own(&trashed);
    assert!(!trashed.exists());
}
