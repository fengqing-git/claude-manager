use std::fs;
use std::io::Write;

use cm_model::DiskLocationId;
use cm_store::DiskMoveStep;

use super::*;
use crate::account_files::other_copy;

const MIB: u64 = 1024 * 1024;

fn file(path: &Path, mebibytes: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = fs::File::create(path).unwrap();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut chunk = vec![0_u8; MIB as usize];
    for _ in 0..mebibytes {
        for byte in &mut chunk {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = state as u8;
        }
        file.write_all(&chunk).unwrap();
    }
    file.sync_all().unwrap();
}

/// A copy-on-write clone, as account disks are made; `false` where the volume can't.
fn clone_file(from: &Path, to: &Path) -> bool {
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    let mut command = std::process::Command::new("/bin/cp");
    command.arg("-c").arg(from).arg(to);
    cm_platform::std_child_output(&mut command).is_ok_and(|output| output.status.success())
}

fn about(bytes: u64, mebibytes: u64) -> bool {
    (mebibytes * MIB..(mebibytes + 1) * MIB).contains(&bytes)
}

/// A folder for disks as the app prepares it, on a stand-in for another disk.
fn place(folders: Vec<(InstanceId, String)>) -> (tempfile::TempDir, Place) {
    let disk = tempfile::tempdir().unwrap();
    let mounted = disk.path().canonicalize().unwrap();
    let location = cm_instance::testing::disk_location(&mounted);
    (disk, Place { location, folders })
}

#[test]
fn data_is_split_by_category_and_account() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let (one, two) = (InstanceId::generate(), InstanceId::generate());
    let base = data.join("components/linux/20261001/disk.raw");
    file(&base, 6);
    file(&data.join("downloads/linux.part"), 1);
    file(&data.join("trash/old/disk.img"), 1);
    file(&data.join("conversations/project/session.jsonl"), 1);
    file(&data.join("state.db"), 1);
    file(&data.join("logs/daemon.log"), 1);
    let disk = data.join(format!("instances/{one}/vm/disk.img"));
    let is_cloned = clone_file(&base, &disk);
    if !is_cloned {
        file(&disk, 6);
    }
    file(&data.join(format!("instances/{one}/keys/client")), 1);
    file(
        &data.join(format!("instances/{}/vm/disk.img", InstanceId::generate())),
        1,
    );
    let layout = Layout {
        logs: data.join("logs"),
        data,
    };
    let so_far = Mutex::new(DiskUsage::default());

    let usage = measure(&layout, &[two, one], Duration::from_secs(30), &so_far).usage;
    assert!(!usage.is_partial);
    assert!(about(usage.linux_images, 6), "{usage:?}");
    assert!(about(usage.downloads, 1), "{usage:?}");
    assert!(about(usage.trash, 1), "{usage:?}");
    assert!(about(usage.conversations, 1), "{usage:?}");
    assert!(about(usage.logs, 1), "{usage:?}");
    // The settings database and a leftover account folder.
    assert!(about(usage.other, 2), "{usage:?}");
    let accounts: Vec<InstanceId> = usage.accounts.iter().map(|a| a.instance).collect();
    assert_eq!(accounts, [two, one], "accounts keep their order");
    assert_eq!(usage.accounts[0].linux, 0);
    // The cloned disk shares all of its blocks with the base image.
    let linux_mebibytes = if is_cloned { 1 } else { 7 };
    assert!(about(usage.accounts[1].linux, linux_mebibytes), "{usage:?}");
    assert_eq!(*so_far.lock().unwrap(), usage);
}

#[test]
fn running_out_of_time_gives_a_partial_answer() {
    let root = tempfile::tempdir().unwrap();
    file(&root.path().join("data/state.db"), 1);
    let layout = Layout {
        data: root.path().join("data"),
        logs: root.path().join("logs"),
    };
    let usage = measure(&layout, &[], Duration::ZERO, &Mutex::default()).usage;
    assert!(usage.is_partial);
}

#[test]
fn disks_in_another_folder_count_for_their_accounts() {
    let (one, two) = (InstanceId::generate(), InstanceId::generate());
    let (_disk, place) = place(vec![
        (one, one.to_string()),
        (two, format!(".moving-{two}")),
    ]);
    let there = &place.location.root;
    file(&there.join(format!("{one}/disk.img")), 2);
    file(&there.join(format!(".moving-{two}/disk.img")), 1);
    file(&there.join(".trash/old/disk.img"), 1);
    // Of another computer that uses the same disk.
    file(
        &there.join(format!("{}/disk.img", InstanceId::generate())),
        1,
    );
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    file(&data.join(format!("instances/{one}/instance.json")), 1);
    let layout = Layout {
        logs: data.join("logs"),
        data,
    };
    let so_far = Mutex::new(DiskUsage::default());

    let walk = measure(&layout, &[one, two], Duration::from_secs(30), &so_far);
    assert!(about(walk.usage.accounts[0].linux, 1), "{:?}", walk.usage);
    let usage = walk.with_places(&[(place, true)], &so_far);

    assert!(!usage.is_partial);
    assert!(about(usage.accounts[0].linux, 3), "{usage:?}");
    assert!(about(usage.accounts[1].linux, 1), "{usage:?}");
    assert!(about(usage.trash, 1), "{usage:?}");
    assert_eq!(usage.other, 0);
    assert_eq!(*so_far.lock().unwrap(), usage);
}

#[test]
fn a_disk_that_is_away_makes_the_answer_partial() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout {
        data: root.path().join("data"),
        logs: root.path().join("logs"),
    };
    let account = InstanceId::generate();
    let measured = |folders, is_there| {
        let (_disk, place) = place(folders);
        let so_far = Mutex::default();
        measure(&layout, &[account], Duration::from_secs(30), &so_far)
            .with_places(&[(place, is_there)], &so_far)
    };
    let folders = vec![(account, account.to_string())];

    assert!(measured(folders.clone(), false).is_partial);
    // Nothing was made there yet, as for an account that never started.
    assert!(!measured(folders, true).is_partial);
    assert!(
        !measured(Vec::new(), false).is_partial,
        "no account's disk is there"
    );
}

#[tokio::test]
async fn folders_for_disks_are_looked_for_first() {
    let (_disk, there) = place(Vec::new());
    let (disk, away) = place(Vec::new());
    drop(disk);

    let looked = looked_for(vec![there, away]).await;

    let found: Vec<bool> = looked.iter().map(|(_, is_there)| *is_there).collect();
    assert_eq!(found, [true, false]);
}

#[test]
fn both_copies_of_a_disk_that_is_moved_count() {
    let (from, to) = (DiskLocationId::generate(), DiskLocationId::generate());
    let instance = InstanceId::generate();
    let moving = |from, to, step| DiskMoveRecord {
        instance,
        move_id: uuid::Uuid::new_v4(),
        from,
        to,
        step,
        started_at: jiff::Timestamp::now(),
        total_bytes: None,
        error: None,
    };
    let copying = moving(Some(from), Some(to), DiskMoveStep::Copying);
    let names = vec![format!(".moving-{instance}"), instance.to_string()];
    assert_eq!(other_copy(&copying), Some((to, names)));
    let switched = moving(Some(from), Some(to), DiskMoveStep::Confirming);
    assert_eq!(
        other_copy(&switched),
        Some((from, vec![instance.to_string()]))
    );
    // The data folder is measured whole.
    let out_of_it = moving(None, Some(to), DiskMoveStep::RemovingOld);
    assert_eq!(other_copy(&out_of_it), None);
    let into_it = moving(Some(from), None, DiskMoveStep::Copying);
    assert_eq!(other_copy(&into_it), None);
}
