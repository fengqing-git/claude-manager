#![allow(clippy::unwrap_used)]

use std::time::Duration;

use super::*;

/// An ended command's record, started at `started_ms`.
fn ended(name: &str, started_ms: u64) -> Record {
    Record {
        kind: RecordKind::Detached,
        id: name.to_owned(),
        pid: 999_999,
        start_us: Some(1),
        command: "make".to_owned(),
        cwd: "/tmp".to_owned(),
        started_ms,
        log: None,
        descendants: Vec::new(),
        output: String::new(),
        end: None,
        group_gone: true,
    }
}

#[test]
fn a_record_forgotten_while_it_is_noted_is_not_written_back() {
    let dir = tempfile::tempdir().unwrap();
    write_json(&record_path(dir.path(), "d1"), &ended("d1", 1)).unwrap();
    set_marker(dir.path(), "d1", Marker::Reported).unwrap();
    let path = record_path(dir.path(), "d1");
    let (removed, has_removed) = std::sync::mpsc::channel();
    let folder = dir.path().to_owned();
    let mut forgetting = None;
    let was_there = rewrite(&path, |record| {
        // As a job's oldest records are forgotten meanwhile: without waiting for this, it would
        // be gone before this is written, and come back without its end being told.
        forgetting = Some(std::thread::spawn(move || {
            remove_record(&folder, "d1");
            removed.send(()).unwrap();
        }));
        let _ = has_removed.recv_timeout(Duration::from_millis(300));
        record.descendants.clear();
    })
    .unwrap();
    assert!(was_there);
    forgetting.unwrap().join().unwrap();
    assert!(!path.exists(), "written back");
    assert!(records(dir.path()).is_empty());
    assert!(!rewrite(&path, |_| {}).unwrap(), "nothing to change");
    assert!(!path.exists());
}

#[test]
fn of_a_full_folder_the_latest_commands_are_read_whatever_their_names() {
    let dir = tempfile::tempdir().unwrap();
    // cm-hostctl names a detached command after its pid: old ones may have high numbers.
    for pid in 90_000_u32..90_520 {
        let name = format!("d{pid}");
        let record = ended(&name, 1_000 + u64::from(pid) - 90_000);
        write_json(&record_path(dir.path(), &name), &record).unwrap();
    }
    for number in 1..=3 {
        let name = format!("j{number}");
        write_json(
            &record_path(dir.path(), &name),
            &ended(&name, 1_000_000 + number),
        )
        .unwrap();
    }
    let read: Vec<String> = records(dir.path())
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(read.len(), MAX_RECORDS);
    assert_eq!(read[..4], ["j3", "j2", "j1", "d90519"]);
    assert_eq!(read.last().map(String::as_str), Some("d90011"));
}

#[test]
fn records_are_newest_first_by_when_they_started() {
    let dir = tempfile::tempdir().unwrap();
    for (name, started_ms) in [("d70000", 10), ("j1", 30), ("j2", 30), ("r3", 20)] {
        write_json(&record_path(dir.path(), name), &ended(name, started_ms)).unwrap();
    }
    let read: Vec<String> = records(dir.path())
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(read, ["j2", "j1", "r3", "d70000"]);
}
