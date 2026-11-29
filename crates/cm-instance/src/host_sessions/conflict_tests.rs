use super::*;
use std::fs::OpenOptions;
use std::io::Write;

fn staged(paths: &DataPaths, account: Uuid, project: &Project, id: Uuid) -> PathBuf {
    host_session_directory(paths, account)
        .join(records::project_key(
            &crate::guest_path::guest_path(&project.path).unwrap(),
        ))
        .join(format!("{id}.jsonl"))
}

fn archive(paths: &DataPaths, account: Uuid) -> PathBuf {
    host_session_directory(paths, account)
        .parent()
        .unwrap()
        .join("archive")
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn append(path: &Path, bytes: &[u8]) {
    OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

/// Both sides add a different status record, which no later write can reconcile.
fn diverge(host: &Path, remote: &Path, id: Uuid) {
    for (path, value) in [(host, "host"), (remote, "VM")] {
        append(
            path,
            format!(
                "{}\n",
                json!({"type":"custom-title", "sessionId": id, "customTitle": value})
            )
            .as_bytes(),
        );
    }
}

fn conflicted() -> (
    tempfile::TempDir,
    DataPaths,
    Project,
    Uuid,
    PathBuf,
    PathBuf,
    Uuid,
) {
    let (temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    let host = host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "common"),
    );
    let account = Uuid::new_v4();
    HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let remote = staged(&paths, account, &project, id);
    diverge(&host, &remote, id);
    (temp, paths, project, account, host, remote, id)
}

#[test]
fn a_growing_conflicted_conversation_keeps_one_copy_per_side() {
    let (_temp, paths, project, account, host, remote, id) = conflicted();
    let projects = std::slice::from_ref(&project);
    let archive = archive(&paths, account);
    let expected = vec![
        format!("conflict-host-{id}.jsonl"),
        format!("conflict-vm-{id}.jsonl"),
    ];
    let mut sync = HostSessionSync::default();
    assert_eq!(sync.sync(&paths, account, projects).unwrap().conflicts, 2);
    assert_eq!(names(&archive).len(), 2);
    let first_copy = fs::read(&host).unwrap();

    for round in 0..30 {
        append(
            &host,
            &transcript(&written(&project), id, &format!("still writing {round}")),
        );
        sync.sync(&paths, account, projects).unwrap();
        assert_eq!(
            names(&archive).len(),
            2,
            "copies after {} writes",
            round + 1
        );
    }
    assert_eq!(names(&archive), expected);
    let host_copy = archive.join(&expected[0]);
    assert_eq!(fs::read(&host_copy).unwrap(), first_copy);
    assert_eq!(
        fs::read(archive.join(&expected[1])).unwrap(),
        fs::read(&remote).unwrap()
    );

    let mut restarted = HostSessionSync::default();
    assert_eq!(
        restarted.sync(&paths, account, projects).unwrap().conflicts,
        0
    );
    assert_eq!(names(&archive), expected);

    restarted.clock_skew = conflicts::QUIET;
    assert_eq!(
        restarted.sync(&paths, account, projects).unwrap().conflicts,
        1
    );
    assert_eq!(names(&archive), expected);
    assert_eq!(fs::read(&host_copy).unwrap(), fs::read(&host).unwrap());
    assert_eq!(
        restarted.sync(&paths, account, projects).unwrap().conflicts,
        0
    );
    assert_eq!(names(&archive), expected);
}

// Unix only: the stand-in for a full archive is a sparse file.
#[cfg(unix)]
#[test]
fn conflict_copies_stop_at_the_limit_and_never_delete_older_copies() {
    let (_temp, paths, project, account, host, remote, id) = conflicted();
    let projects = std::slice::from_ref(&project);
    let archive = archive(&paths, account);
    fs::create_dir_all(&archive).unwrap();
    let older = archive.join(format!("conflict-host-{}.jsonl", Uuid::new_v4()));
    fs::File::create(&older)
        .unwrap()
        .set_len(conflicts::MAX_TOTAL)
        .unwrap();
    let host_before = fs::read(&host).unwrap();
    let remote_before = fs::read(&remote).unwrap();
    let mut sync = HostSessionSync::default();
    assert_eq!(sync.sync(&paths, account, projects).unwrap().conflicts, 0);
    assert_eq!(names(&archive).len(), 1);
    assert_eq!(fs::metadata(&older).unwrap().len(), conflicts::MAX_TOTAL);
    assert_eq!(fs::read(&host).unwrap(), host_before);
    assert_eq!(fs::read(&remote).unwrap(), remote_before);

    fs::remove_file(&older).unwrap();
    assert_eq!(sync.sync(&paths, account, projects).unwrap().conflicts, 2);
    assert_eq!(
        names(&archive),
        vec![
            format!("conflict-host-{id}.jsonl"),
            format!("conflict-vm-{id}.jsonl"),
        ]
    );
}

#[test]
fn leftovers_of_an_interrupted_sync_go_and_older_archives_stay() {
    let (_temp, paths, project) = fixture();
    let id = Uuid::new_v4();
    host_file(
        &paths,
        &written(&project),
        id,
        &transcript(&written(&project), id, "kept"),
    );
    let account = Uuid::new_v4();
    HostSessionSync::default()
        .sync(&paths, account, std::slice::from_ref(&project))
        .unwrap();
    let archive = archive(&paths, account);
    let kept = [
        format!("{}-{id}.jsonl", Uuid::new_v4()),
        format!("{}-{id}-title-host.json", Uuid::new_v4()),
    ];
    for name in &kept {
        fs::write(archive.join(name), b"older archive").unwrap();
    }
    for name in [
        format!("pending-{}", Uuid::new_v4()),
        format!("partial-conflict-host-{id}.jsonl"),
    ] {
        fs::write(archive.join(name), b"interrupted").unwrap();
    }
    let outside = paths.instances.join("outside.jsonl");
    fs::write(&outside, b"not an archive").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        &outside,
        archive.join(format!("partial-conflict-vm-{id}.jsonl")),
    )
    .unwrap();
    HostSessionSync::default()
        .sync(&paths, account, &[project])
        .unwrap();
    let mut expected = kept.to_vec();
    expected.sort();
    assert_eq!(names(&archive), expected);
    assert_eq!(fs::read(outside).unwrap(), b"not an archive");
}
