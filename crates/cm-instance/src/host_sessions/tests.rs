use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::spec::FolderIdentity;

#[path = "conflict_tests.rs"]
mod conflict;
#[path = "extended_tests.rs"]
mod extended;

fn transcript(cwd: &Path, id: Uuid, message: &str) -> Vec<u8> {
    format!("{}\n", json!({"type":"user", "uuid":Uuid::new_v4(), "sessionId": id, "cwd":cwd.to_str().unwrap(), "message":{"role":"user","content":message}})).into_bytes()
}

/// The folder as Claude Code on this computer writes it in a transcript and names its project
/// folder: on Windows a share is `\\?\C:\…`, but Claude writes `C:\…`.
fn written(project: &Project) -> PathBuf {
    paths::native(&project.path).unwrap()
}

fn fixture() -> (tempfile::TempDir, DataPaths, Project) {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let project_path = root.join("project");
    fs::create_dir(&project_path).unwrap();
    let project = Project {
        identity: FolderIdentity::of(&project_path).unwrap(),
        path: project_path,
        read_only: true,
    };
    let paths = DataPaths {
        instances: root.join("instances"),
        conversations: root.join("pool"),
        mac_conversations: root.join("host"),
    };
    fs::create_dir(&paths.mac_conversations).unwrap();
    (temp, paths, project)
}

fn host_file(paths: &DataPaths, project: &Path, id: Uuid, bytes: &[u8]) -> PathBuf {
    let dir = paths
        .mac_conversations
        .join(records::project_key(project.to_str().unwrap()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn scoped_import_roundtrip_preserves_host_bytes_and_guest_append() {
    let (_temp, paths, project) = fixture();
    let account = Uuid::new_v4();
    let id = Uuid::new_v4();
    let first = transcript(&written(&project), id, "host");
    let host = host_file(&paths, &written(&project), id, &first);
    let mut sync = HostSessionSync::default();
    assert_eq!(
        sync.sync(&paths, account, std::slice::from_ref(&project))
            .unwrap()
            .imported,
        1
    );
    let staged = host_session_directory(&paths, account)
        .join(records::project_key(
            &crate::guest_path::guest_path(&project.path).unwrap(),
        ))
        .join(format!("{id}.jsonl"));
    let mut next = fs::read(&staged).unwrap();
    next.extend(transcript(
        Path::new(&crate::guest_path::guest_path(&project.path).unwrap()),
        id,
        "guest",
    ));
    fs::write(&staged, next).unwrap();
    assert_eq!(
        sync.sync(&paths, account, std::slice::from_ref(&project))
            .unwrap()
            .exported,
        1
    );
    let result = fs::read(&host).unwrap();
    assert!(result.starts_with(&first));
    assert_eq!(
        result
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .count(),
        2
    );
    let before = result;
    sync.sync(&paths, account, &[project]).unwrap();
    assert_eq!(fs::read(host).unwrap(), before);
}

#[test]
fn unauthorized_projects_colliding_keys_and_forged_ids_are_not_imported() {
    let (_temp, paths, project) = fixture();
    let outside = project.path.parent().unwrap().join("project-other");
    fs::create_dir(&outside).unwrap();
    let id = Uuid::new_v4();
    host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&outside, id, "private"),
    );
    let other = Uuid::new_v4();
    host_file(
        &paths,
        &written(&project),
        other,
        &transcript(&written(&project), id, "forged session"),
    );
    let account = Uuid::new_v4();
    let report = HostSessionSync::default()
        .sync(&paths, account, &[project])
        .unwrap();
    assert_eq!(report.imported, 0);
    assert_eq!(
        fs::read_dir(host_session_directory(&paths, account))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn revocation_withdraws_copies_without_deleting_originals() {
    let (_temp, paths, project) = fixture();
    let account = Uuid::new_v4();
    let id = Uuid::new_v4();
    let original = transcript(&written(&project), id, "preserve");
    let host = host_file(&paths, &written(&project), id, &original);
    let mut sync = HostSessionSync::default();
    sync.sync(&paths, account, &[project]).unwrap();
    sync.sync(&paths, account, &[]).unwrap();
    assert_eq!(
        fs::read_dir(host_session_directory(&paths, account))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(fs::read(host).unwrap(), original);
    assert!(
        fs::read_dir(
            host_session_directory(&paths, account)
                .parent()
                .unwrap()
                .join("archive")
        )
        .unwrap()
        .next()
        .is_some()
    );
}

#[test]
fn incomplete_records_are_deferred_and_conflicts_preserve_both_files() {
    let (_temp, paths, project) = fixture();
    let account = Uuid::new_v4();
    let id = Uuid::new_v4();
    let first = transcript(&written(&project), id, "first");
    let host = host_file(&paths, &written(&project), id, &first[..first.len() - 1]);
    let mut sync = HostSessionSync::default();
    assert_eq!(
        sync.sync(&paths, account, std::slice::from_ref(&project))
            .unwrap()
            .imported,
        0
    );
    fs::write(&host, &first).unwrap();
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let staged = host_session_directory(&paths, account)
        .join(records::project_key(
            &crate::guest_path::guest_path(&project.path).unwrap(),
        ))
        .join(format!("{id}.jsonl"));
    let mut changed: Value = serde_json::from_slice(&fs::read(&staged).unwrap()).unwrap();
    changed["message"]["content"] = json!("conflict");
    fs::write(&staged, format!("{changed}\n")).unwrap();
    assert!(sync.sync(&paths, account, &[project]).unwrap().conflicts > 0);
    assert_eq!(fs::read(host).unwrap(), first);
}

#[cfg(unix)]
#[test]
fn symlinks_and_hardlinks_cannot_supply_host_or_staged_transcripts() {
    use std::os::unix::fs::symlink;
    let (_temp, paths, project) = fixture();
    let account = Uuid::new_v4();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "secret"),
    );
    fs::hard_link(&host, host.with_extension("copy")).unwrap();
    let report = HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.imported, 0);
    fs::remove_file(host.with_extension("copy")).unwrap();
    let real = host.with_extension("original");
    fs::rename(&host, &real).unwrap();
    symlink(&real, &host).unwrap();
    let report = HostSessionSync::default()
        .sync(&paths, account, &[project])
        .unwrap();
    assert_eq!(report.imported, 0);
}

#[test]
fn keys_match_claude_encoding_and_long_utf16_hash() {
    assert_eq!(records::project_key("/a_b/c-d"), "-a-b-c-d");
    assert_eq!(
        records::project_key("/a/b/c-d"),
        records::project_key("/a-b/c_d")
    );
    let path = format!("/{}", "a".repeat(210));
    assert!(
        records::project_key(&path).starts_with(&format!("{}-", &path.replace('/', "-")[..200]))
    );
}

#[cfg(windows)]
#[test]
fn ordinary_windows_transcript_imports_into_a_verbatim_share_and_writes_back() {
    let (_temp, paths, project) = fixture();
    assert!(project.path.to_str().unwrap().starts_with(r"\\?\"));
    let native = paths::native(&project.path).unwrap();
    assert!(!native.to_str().unwrap().starts_with(r"\\?\"));
    let account = Uuid::new_v4();
    let id = Uuid::new_v4();
    let first = transcript(&native, id, "ordinary Windows Claude cwd");
    let host = host_file(&paths, &native, id, &first);
    let mut sync = HostSessionSync::default();
    assert_eq!(
        sync.sync(&paths, account, std::slice::from_ref(&project))
            .unwrap()
            .imported,
        1
    );
    let guest = crate::guest_path::guest_path(&native).unwrap();
    let staged = host_session_directory(&paths, account)
        .join(records::project_key(&guest))
        .join(format!("{id}.jsonl"));
    let mut contents = fs::read(&staged).unwrap();
    contents.extend(transcript(Path::new(&guest), id, "guest append"));
    fs::write(&staged, contents).unwrap();
    assert_eq!(
        sync.sync(&paths, account, std::slice::from_ref(&project))
            .unwrap()
            .exported,
        1
    );
    let after = fs::read(&host).unwrap();
    assert!(after.starts_with(&first));
    assert_eq!(
        after
            .split(|byte| *byte == b'\n')
            .filter(|row| !row.is_empty())
            .count(),
        2
    );
    assert_eq!(fs::read_dir(&paths.mac_conversations).unwrap().count(), 1);
    assert!(records::authorized(&native, std::slice::from_ref(&project)));
    assert!(records::authorized(
        &project.path,
        std::slice::from_ref(&project)
    ));
    assert!(!records::authorized(
        &native.with_file_name("PROJECT"),
        std::slice::from_ref(&project)
    ));
    assert!(!records::authorized(
        &native.join(".."),
        std::slice::from_ref(&project)
    ));
    assert!(paths::native(Path::new(r"\\server\share\project")).is_none());
    assert!(paths::native(Path::new(r"\\?\UNC\server\share\project")).is_none());
    assert!(paths::native(Path::new(r"C:\project:stream")).is_none());
}

fn staged_count(paths: &DataPaths, account: Uuid) -> usize {
    let Ok(folders) = fs::read_dir(host_session_directory(paths, account)) else {
        return 0;
    };
    folders
        .flatten()
        .map(|folder| {
            fs::read_dir(folder.path())
                .unwrap()
                .flatten()
                .filter(|file| file.file_name().to_string_lossy().ends_with(".jsonl"))
                .count()
        })
        .sum()
}

#[test]
fn a_stop_request_interrupts_copying_and_a_later_sync_finishes_it() {
    let (_temp, paths, project) = fixture();
    let account = Uuid::new_v4();
    for message in ["one", "two", "three"] {
        let id = Uuid::new_v4();
        host_file(
            &paths,
            &written(&project),
            id,
            &transcript(&written(&project), id, message),
        );
    }
    let mut sync = HostSessionSync::default();
    let stopped = sync
        .sync_until(
            &paths,
            account,
            std::slice::from_ref(&project),
            &AtomicBool::new(true),
        )
        .unwrap_err();
    assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
    assert_eq!(staged_count(&paths, account), 0);
    let report = sync
        .sync_until(&paths, account, &[project], &AtomicBool::new(false))
        .unwrap();
    assert_eq!(report.imported, 3);
    assert_eq!(staged_count(&paths, account), 3);
}

#[test]
fn preparing_only_takes_away_projects_no_longer_seen_and_copies_nothing() {
    let (_temp, paths, kept) = fixture();
    let gone_path = kept.path.parent().unwrap().join("gone");
    fs::create_dir(&gone_path).unwrap();
    let gone = Project {
        identity: FolderIdentity::of(&gone_path).unwrap(),
        path: gone_path,
        read_only: false,
    };
    let account = Uuid::new_v4();
    for project in [&kept, &gone] {
        let id = Uuid::new_v4();
        host_file(
            &paths,
            &written(project),
            id,
            &transcript(&written(project), id, "before"),
        );
    }
    let mut sync = HostSessionSync::default();
    let both = [kept.clone(), gone.clone()];
    assert_eq!(sync.sync(&paths, account, &both).unwrap().imported, 2);
    let later = Uuid::new_v4();
    host_file(
        &paths,
        &kept.path,
        later,
        &transcript(&kept.path, later, "after"),
    );

    let report = sync
        .prepare(&paths, account, std::slice::from_ref(&kept))
        .unwrap();
    assert_eq!((report.imported, report.exported), (0, 0));
    assert_eq!(
        report.reasons.project_scope, 1,
        "the gone project's copy is taken away"
    );
    assert_eq!(staged_count(&paths, account), 1);
    assert_eq!(sync.sync(&paths, account, &[kept]).unwrap().imported, 1);
    assert_eq!(staged_count(&paths, account), 2);
}
