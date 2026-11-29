use super::*;
use sha2::{Digest, Sha256};
use std::fs::{File, FileTimes, OpenOptions};
use std::io::{Read, Write};
use std::time::{Duration, SystemTime};

fn staged(paths: &DataPaths, account: Uuid, project: &Project, id: Uuid) -> PathBuf {
    host_session_directory(paths, account)
        .join(records::project_key(
            &crate::guest_path::guest_path(&project.path).unwrap(),
        ))
        .join(format!("{id}.jsonl"))
}
fn title_path(history: &Path) -> PathBuf {
    history
        .parent()
        .unwrap()
        .join(history.file_stem().unwrap())
        .join("custom-title.json")
}
fn title(path: &Path, value: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        serde_json::to_vec(&json!({"customTitle":value})).unwrap(),
    )
    .unwrap();
}
fn title_value(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn append(path: &Path, bytes: &[u8]) {
    OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}
fn digest(path: &Path) -> [u8; 32] {
    let mut file = File::open(path).unwrap();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut hash = Sha256::new();
    loop {
        let length = file.read(&mut buffer).unwrap();
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    hash.finalize().into()
}

#[test]
fn full_project_history_keeps_later_scratch_cwds_without_sharing_their_files() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let mut original = transcript(&written(&project), id, "project-owned");
    let scratch = project
        .path
        .parent()
        .unwrap()
        .join("already-removed-scratch");
    original.extend(transcript(&scratch, id, "historical scratch"));
    let host = host_file(&paths, &written(&project), id, &original);
    let account = Uuid::new_v4();
    let report = HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.imported, 1);
    assert!(!scratch.exists());
    assert_eq!(fs::read(&host).unwrap(), original);
    #[cfg(not(windows))]
    assert_eq!(
        fs::read(staged(&paths, account, &project, id)).unwrap(),
        original
    );
    assert!(records::authorized(
        &project.path,
        std::slice::from_ref(&project)
    ));
    assert!(!records::authorized(&scratch, &[project]));
}

#[test]
fn first_outside_cwd_and_later_traversal_still_reject_the_entire_file() {
    let (_temp, paths, project) = fixture();
    let outside = project.path.parent().unwrap().join("outside");
    fs::create_dir(&outside).unwrap();
    let first_id = Uuid::new_v4();
    let mut wrong_first = transcript(&outside, first_id, "outside");
    wrong_first.extend(transcript(&written(&project), first_id, "shared later"));
    host_file(&paths, &written(&project), first_id, &wrong_first);
    let second_id = Uuid::new_v4();
    let mut traversal = transcript(&written(&project), second_id, "valid first");
    // Joined by hand: a verbatim Windows path would lose the `..` on the way.
    let climbing = PathBuf::from(format!("{}/../outside", written(&project).display()));
    traversal.extend(transcript(&climbing, second_id, "traversal"));
    host_file(&paths, &written(&project), second_id, &traversal);
    let report = HostSessionSync::default()
        .sync(&paths, Uuid::new_v4(), &[project])
        .unwrap();
    assert_eq!(report.imported, 0);
    assert_eq!(report.reasons.project_scope, 2);
}

#[test]
fn metadata_repeated_values_preserve_order_across_incremental_roundtrips() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let mut first = transcript(&written(&project), id, "message");
    let metadata = |name: &str| {
        format!("{{\"type\":\"custom-title\",\"sessionId\":\"{id}\",\"customTitle\":\"{name}\"}}\n")
    };
    first.extend(metadata("A").as_bytes());
    let host = host_file(&paths, &written(&project), id, &first);
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    append(&host, metadata("B").as_bytes());
    append(&host, metadata("A").as_bytes());
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let remote = staged(&paths, account, &project, id);
    let values: Vec<Value> = fs::read(&remote)
        .unwrap()
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    let names: Vec<&str> = values
        .iter()
        .filter_map(|value| value.get("customTitle").and_then(Value::as_str))
        .collect();
    assert_eq!(names, ["A", "B", "A"]);
    let before = fs::read(&remote).unwrap();
    sync.sync(&paths, account, &[project]).unwrap();
    assert_eq!(fs::read(remote).unwrap(), before);
}

#[test]
fn raw_mapping_only_replaces_exact_top_level_path_values() {
    let raw = br#" {"type":"user", "cw\u0064" : "C:\\old", "message":{"cwd":"C:\\old","content":"literal } , \\\" \\ and \u4e00"},"projectPath":"C:\\old","tail":[{"x":"y"}]} 
"#;
    let mapped = super::super::raw::replace(
        raw,
        &[
            ("cwd", br#""/mnt/cm-host/c/old""#.to_vec()),
            ("projectPath", br#""/mnt/cm-host/c/old""#.to_vec()),
        ],
    )
    .unwrap();
    assert!(
        mapped.starts_with(br#" {"type":"user", "cw\u0064" : "/mnt/cm-host/c/old", "message""#)
    );
    let value: Value = serde_json::from_slice(&mapped).unwrap();
    assert_eq!(value["cwd"], "/mnt/cm-host/c/old");
    assert_eq!(value["message"]["cwd"], r"C:\old");
    assert!(mapped.ends_with(b" \n"));
    let old: Value = serde_json::from_slice(raw).unwrap();
    assert_eq!(value["message"], old["message"]);
}

#[test]
fn new_copy_preserves_raw_native_field_order_and_original_mtime() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let bytes = format!("{{\"type\":\"user\",\"cwd\":{},\"sessionId\":\"{id}\",\"message\":{{\"content\":\"native order\"}},\"uuid\":\"{}\"}}\n", serde_json::to_string(&written(&project)).unwrap(), Uuid::new_v4()).into_bytes();
    let host = host_file(&paths, &written(&project), id, &bytes);
    let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    // Windows changes times only through a handle that may write attributes.
    OpenOptions::new()
        .write(true)
        .open(&host)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    let account = Uuid::new_v4();
    HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let remote = staged(&paths, account, &project, id);
    #[cfg(not(windows))]
    assert_eq!(fs::read(&remote).unwrap(), bytes);
    assert_eq!(fs::metadata(&remote).unwrap().modified().unwrap(), modified);
    assert_eq!(fs::read(host).unwrap(), bytes);
}

#[test]
fn title_sidecars_import_and_roundtrip_without_touching_original_transcripts() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let original = transcript(&written(&project), id, "preserve transcript");
    let host = host_file(&paths, &written(&project), id, &original);
    let host_title = title_path(&host);
    title(&host_title, "initial title");
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    OpenOptions::new()
        .write(true)
        .open(&host_title)
        .unwrap()
        .set_times(FileTimes::new().set_modified(old))
        .unwrap();
    fs::write(
        host_title.parent().unwrap().join("private-other.json"),
        b"not shared",
    )
    .unwrap();
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let remote = staged(&paths, account, &project, id);
    let remote_title = title_path(&remote);
    assert_eq!(title_value(&remote_title)["customTitle"], "initial title");
    assert_eq!(
        fs::metadata(&remote_title).unwrap().modified().unwrap(),
        old
    );
    assert!(
        !remote_title
            .parent()
            .unwrap()
            .join("private-other.json")
            .exists()
    );
    title(&remote_title, "VM rename");
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(title_value(&host_title)["customTitle"], "VM rename");
    title(&host_title, "host rename");
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(title_value(&remote_title)["customTitle"], "host rename");
    assert_eq!(fs::read(&host).unwrap(), original);
    let files = session_files(&host_session_directory(&paths, account)).unwrap();
    assert_eq!(files.len(), 2);
    assert!(
        files
            .iter()
            .any(|file| file.name == format!("{id}/custom-title.json"))
    );
    sync.sync(&paths, account, &[]).unwrap();
    assert!(
        fs::read_dir(host_session_directory(&paths, account))
            .unwrap()
            .next()
            .is_none()
    );
    assert_eq!(title_value(&host_title)["customTitle"], "host rename");
}

#[test]
fn simultaneous_sidecar_changes_preserve_both_and_do_not_repeat_archives() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "message"),
    );
    title(&title_path(&host), "initial");
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let remote = staged(&paths, account, &project, id);
    title(&title_path(&host), "host update");
    title(&title_path(&remote), "VM update");
    let report = sync
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.conflicts, 1);
    assert_eq!(
        title_value(&title_path(&host))["customTitle"],
        "host update"
    );
    assert_eq!(
        title_value(&title_path(&remote))["customTitle"],
        "VM update"
    );
    let archive = host_session_directory(&paths, account)
        .parent()
        .unwrap()
        .join("archive");
    let count = fs::read_dir(&archive).unwrap().count();
    assert_eq!(count, 2);
    sync.sync(&paths, account, &[project]).unwrap();
    assert_eq!(fs::read_dir(archive).unwrap().count(), count);
}

#[test]
fn divergent_metadata_is_a_preserved_conflict_instead_of_an_inconsistent_union() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let original = transcript(&written(&project), id, "common message");
    let host = host_file(&paths, &written(&project), id, &original);
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let remote = staged(&paths, account, &project, id);
    append(
        &host,
        format!("{{\"type\":\"custom-title\",\"sessionId\":\"{id}\",\"customTitle\":\"host\"}}\n")
            .as_bytes(),
    );
    append(
        &remote,
        format!("{{\"type\":\"custom-title\",\"sessionId\":\"{id}\",\"customTitle\":\"VM\"}}\n")
            .as_bytes(),
    );
    let host_before = fs::read(&host).unwrap();
    let remote_before = fs::read(&remote).unwrap();
    let report = sync
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.conflicts, 2);
    assert_eq!(fs::read(&host).unwrap(), host_before);
    assert_eq!(fs::read(&remote).unwrap(), remote_before);
    let archive = host_session_directory(&paths, account)
        .parent()
        .unwrap()
        .join("archive");
    let count = fs::read_dir(&archive).unwrap().count();
    assert_eq!(count, 2);
    sync.sync(&paths, account, &[project]).unwrap();
    assert_eq!(fs::read_dir(archive).unwrap().count(), count);
}

#[test]
fn orphan_and_unknown_sidecars_cannot_be_mirrored_or_exposed() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "main"),
    );
    let invalid = title_path(&host);
    title(&invalid, "title");
    fs::write(&invalid, br#"{"customTitle":"title","outside":"private"}"#).unwrap();
    let orphan = host
        .parent()
        .unwrap()
        .join(Uuid::new_v4().to_string())
        .join("custom-title.json");
    title(&orphan, "orphan");
    let original = fs::read(&invalid).unwrap();
    let account = Uuid::new_v4();
    let report = HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.imported, 1);
    assert!(report.reasons.invalid_records > 0);
    let current = host_session_directory(&paths, account);
    assert_eq!(session_files(&current).unwrap().len(), 1);
    assert!(!title_path(&staged(&paths, account, &project, id)).exists());
    assert_eq!(fs::read(invalid).unwrap(), original);
    assert!(orphan.exists());
}

#[cfg(unix)]
#[test]
fn linked_title_files_and_title_directories_are_not_followed() {
    use std::os::unix::fs::symlink;
    let (_temp, paths, project) = fixture();
    let account = Uuid::new_v4();
    let outside = project.path.parent().unwrap().join("private-title.json");
    fs::write(&outside, br#"{"customTitle":"private"}"#).unwrap();
    for kind in 0..3 {
        let id = Uuid::new_v4();
        let host = host_file(
            &paths,
            &written(&project),
            id,
            &transcript(&written(&project), id, "main"),
        );
        let nested = title_path(&host);
        if kind == 2 {
            symlink(outside.parent().unwrap(), nested.parent().unwrap()).unwrap();
        } else {
            fs::create_dir(nested.parent().unwrap()).unwrap();
            if kind == 0 {
                symlink(&outside, &nested).unwrap();
            } else {
                fs::hard_link(&outside, &nested).unwrap();
            }
        }
        let report = HostSessionSync::default()
            .sync(&paths, account, std::slice::from_ref(&project))
            .unwrap();
        assert!(report.rejected > 0);
        assert!(!title_path(&staged(&paths, account, &project, id)).exists());
    }
    assert_eq!(fs::read(outside).unwrap(), br#"{"customTitle":"private"}"#);
    assert_eq!(
        session_files(&host_session_directory(&paths, account))
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn many_metadata_occurrences_merge_once_and_keep_the_last_state() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "main"),
    );
    let mut payload = Vec::new();
    for index in 0..10_000 {
        payload.extend(
            format!(
                "{{\"type\":\"custom-title\",\"sessionId\":\"{id}\",\"customTitle\":\"{}\"}}\n",
                index % 2
            )
            .as_bytes(),
        );
    }
    append(&host, &payload);
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    sync.sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let remote = staged(&paths, account, &project, id);
    let before = fs::read(&remote).unwrap();
    sync.sync(&paths, account, &[project]).unwrap();
    assert_eq!(fs::read(remote).unwrap(), before);
    assert_eq!(before.iter().filter(|byte| **byte == b'\n').count(), 10_001);
}

#[test]
fn metadata_paths_are_normalized_before_prefix_checks_and_do_not_create_false_conflicts() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "main"),
    );
    let metadata = |state: &str| {
        format!(
            "{}\n",
            json!({"type":"cost-state", "sessionId":id,
        "cwd":written(&project).to_str().unwrap(), "state":state})
        )
    };
    append(&host, metadata("first").as_bytes());
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    let first = sync
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(first.conflicts, 0);
    append(&host, metadata("second").as_bytes());
    let next = sync
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(next.conflicts, 0);
    let remote = staged(&paths, account, &project, id);
    let before = fs::read(&remote).unwrap();
    assert_eq!(before.iter().filter(|byte| **byte == b'\n').count(), 3);
    assert_eq!(sync.sync(&paths, account, &[project]).unwrap().conflicts, 0);
    assert_eq!(fs::read(remote).unwrap(), before);
}

#[test]
fn existing_native_message_variants_roundtrip_without_false_conflicts_or_byte_changes() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let mut first: Value =
        serde_json::from_slice(&transcript(&written(&project), id, "native A")).unwrap();
    first["message"]["content"] = json!("native A");
    let mut second = first.clone();
    second["message"]["content"] = json!("native B");
    let original = format!("{first}\n{second}\n{first}\n").into_bytes();
    let host = host_file(&paths, &written(&project), id, &original);
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    let report = sync
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.conflicts, 0);
    let remote = staged(&paths, account, &project, id);
    let remote_before = fs::read(&remote).unwrap();
    #[cfg(not(windows))]
    assert_eq!(remote_before, original);
    let again = HostSessionSync::default()
        .sync(&paths, account, &[project])
        .unwrap();
    assert_eq!(again.conflicts, 0);
    assert_eq!(fs::read(host).unwrap(), original);
    assert_eq!(fs::read(remote).unwrap(), remote_before);
    let archive = host_session_directory(&paths, account)
        .parent()
        .unwrap()
        .join("archive");
    assert_eq!(fs::read_dir(archive).unwrap().count(), 0);
}

#[test]
fn a_new_variant_of_an_existing_message_still_preserves_a_conflict_copy() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let first: Value =
        serde_json::from_slice(&transcript(&written(&project), id, "native A")).unwrap();
    let mut second = first.clone();
    second["message"]["content"] = json!("native B");
    let original = format!("{first}\n{second}\n").into_bytes();
    let host = host_file(&paths, &written(&project), id, &original);
    let account = Uuid::new_v4();
    let mut sync = HostSessionSync::default();
    assert_eq!(
        sync.sync(&paths, account, std::slice::from_ref(&project))
            .unwrap()
            .conflicts,
        0
    );
    let remote = staged(&paths, account, &project, id);
    let mut new: Value = serde_json::from_slice(
        fs::read(&remote)
            .unwrap()
            .split(|byte| *byte == b'\n')
            .next()
            .unwrap(),
    )
    .unwrap();
    new["message"]["content"] = json!("new C");
    append(&remote, format!("{new}\n").as_bytes());
    let remote_before = fs::read(&remote).unwrap();
    let report = sync.sync(&paths, account, &[project]).unwrap();
    assert_eq!(report.conflicts, 1);
    assert_eq!(fs::read(host).unwrap(), original);
    assert_eq!(fs::read(&remote).unwrap(), remote_before);
    let archive = host_session_directory(&paths, account)
        .parent()
        .unwrap()
        .join("archive");
    let copies: Vec<PathBuf> = fs::read_dir(archive)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(fs::read(&copies[0]).unwrap(), remote_before);
}

#[test]
fn malformed_and_oversized_files_do_not_block_other_valid_sessions() {
    let (_temp, paths, project) = fixture();
    let good = Uuid::new_v4();
    host_file(
        &paths,
        &written(&project),
        good,
        &transcript(&written(&project), good, "valid"),
    );
    let bad = Uuid::new_v4();
    let bad_file = host_file(&paths, &written(&project), bad, b"not json\n");
    let huge = Uuid::new_v4();
    let huge_file = host_file(&paths, &written(&project), huge, b"");
    File::options()
        .write(true)
        .open(&huge_file)
        .unwrap()
        .set_len(files::MAX_FILE + 1)
        .unwrap();
    let account = Uuid::new_v4();
    let report = HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(report.reasons.invalid_records, 1);
    assert_eq!(report.reasons.resource_limits, 1);
    assert!(staged(&paths, account, &project, good).exists());
    assert_eq!(fs::read(bad_file).unwrap(), b"not json\n");
    assert_eq!(fs::metadata(huge_file).unwrap().len(), files::MAX_FILE + 1);
}

#[test]
fn records_over_the_line_limit_are_rejected_without_creating_a_copy() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "first"),
    );
    let mut oversized = vec![b' '; records::MAX_LINE + 1];
    oversized.push(b'\n');
    append(&host, &oversized);
    let account = Uuid::new_v4();
    let report = HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.reasons.resource_limits, 1);
    assert!(!staged(&paths, account, &project, id).exists());
}

#[test]
fn transcript_above_the_old_128_mib_limit_streams_without_rewriting_raw_lines() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "large"),
    );
    let mut padding = vec![b' '; 1024 * 1024];
    *padding.last_mut().unwrap() = b'\n';
    let mut file = OpenOptions::new().append(true).open(&host).unwrap();
    for _ in 0..129 {
        file.write_all(&padding).unwrap();
    }
    file.sync_data().unwrap();
    let before = digest(&host);
    let account = Uuid::new_v4();
    let report = HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    assert_eq!(report.imported, 1);
    let remote = staged(&paths, account, &project, id);
    assert!(fs::metadata(&remote).unwrap().len() > 128 * 1024 * 1024);
    // On Windows each cwd is rewritten to its Linux spelling, which changes the length too.
    #[cfg(not(windows))]
    assert_eq!(
        fs::metadata(&remote).unwrap().len(),
        fs::metadata(&host).unwrap().len()
    );
    #[cfg(not(windows))]
    assert_eq!(digest(&remote), before);
    assert_eq!(digest(&host), before);
}
