//! Running out of file descriptors must fail requests cleanly, and recover once fds come back.
//!
//! The limit is per process, so the real test runs in a child of this test binary whose hard limit
//! was lowered by the shell, where `SharedTree::new` cannot raise it again.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::process::Command;

use support::{linux, open};

const FD_LIMIT: u64 = 128;

#[test]
fn running_out_of_fds_fails_cleanly_and_recovers() {
    run_child("fd_limit_child");
}

#[test]
fn listed_directories_hold_one_fd_each() {
    run_child("listed_directories_child");
}

fn run_child(name: &str) {
    let executable = std::env::current_exe().expect("test binary");
    let script = format!(r#"ulimit -n {FD_LIMIT} && exec "$0" --exact {name} --ignored"#);
    let output = Command::new("/bin/sh")
        .args(["-c", &script])
        .arg(executable)
        .output()
        .expect("run the child");
    assert!(
        output.status.success(),
        "child failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("1 passed"),
        "the child did not run: {stdout}"
    );
}

/// Run by `running_out_of_fds_fails_cleanly_and_recovers`, with the limit in place.
#[test]
#[ignore = "run by running_out_of_fds_fails_cleanly_and_recovers, under a lowered fd limit"]
fn fd_limit_child() {
    let (fs, folder, root) = support::one_share();

    // Regular files use one fd per handle, directories two until listed. Hold directories,
    // unlisted, until refused.
    let mut directories = Vec::new();
    for index in 0..FD_LIMIT {
        let dir = fs
            .mkdir(root, &format!("d{index}"), 0o755, 0)
            .expect("MKDIR needs no fd of its own")
            .node;
        match fs.open_dir(dir) {
            Ok(fh) => directories.push((dir, fh)),
            Err(error) => {
                assert_eq!(error, 24, "EMFILE");
                break;
            }
        }
    }
    assert!(
        (directories.len() as u64) < FD_LIMIT,
        "the limit should have been reached"
    );

    // Whatever fails now fails with the right error, and nothing is left half done.
    for index in 0..8 {
        let name = format!("file{index}");
        match fs.create(root, &name) {
            Ok((entry, fh)) => fs.release(entry.node, fh).expect("RELEASE"),
            Err(error) => assert_eq!(error, 24, "EMFILE"),
        }
    }
    assert_eq!(
        fs.read_link(root),
        Err(linux::EINVAL),
        "requests that need no new fd still work"
    );

    for (dir, fh) in directories {
        fs.release_dir(dir, fh).expect("RELEASEDIR");
    }
    let (entry, fh) = fs.create(root, "after").expect("CREATE works again");
    fs.write(entry.node, fh, 0, b"x").expect("WRITE");
    fs.release(entry.node, fh).expect("RELEASE");
    assert!(folder.join("after").exists());
    let fh = fs.open(entry.node, open::RDONLY).expect("OPEN");
    fs.release(entry.node, fh).expect("RELEASE");
}

/// Run by `listed_directories_hold_one_fd_each`, with the limit in place. A guest walking a tree
/// keeps each directory open while it goes through what is below: once listed, a directory keeps
/// only its node's fd, so twice as many stay open as when its listing fd stayed open too, and
/// the process never runs out of fds of its own.
#[test]
#[ignore = "run by listed_directories_hold_one_fd_each, under a lowered fd limit"]
fn listed_directories_child() {
    let (fs, _folder, root) = support::one_share();
    let mut directories = Vec::new();
    for index in 0..FD_LIMIT {
        let dir = fs
            .mkdir(root, &format!("d{index}"), 0o755, 0)
            .expect("MKDIR needs no fd of its own")
            .node;
        let fh = match fs.open_dir(dir) {
            Ok(fh) => fh,
            Err(error) => {
                assert_eq!(error, 24, "EMFILE");
                break;
            }
        };
        assert_eq!(fs.read_dir(dir, fh, 0, 4096).expect("READDIR").len(), 2);
        directories.push((dir, fh));
    }
    // The handles' share of 128 fds is 64: two to open one, one to keep it once listed.
    assert!(
        directories.len() >= 60,
        "only {} listed directories open",
        directories.len()
    );
    assert!(
        (directories.len() as u64) < FD_LIMIT,
        "the budget should have been reached"
    );

    // Each can still be listed again and gone through at the cap.
    for &(dir, fh) in &directories {
        assert_eq!(fs.read_dir(dir, fh, 0, 4096).expect("rewind").len(), 2);
    }
    let (dir, fh) = directories[0];
    assert_eq!(
        fs.read_dir_plus(dir, fh, 0, 4096)
            .expect("READDIRPLUS")
            .len(),
        2
    );

    for (dir, fh) in directories {
        fs.release_dir(dir, fh).expect("RELEASEDIR");
    }
    let (entry, fh) = fs.create(root, "after").expect("CREATE after the release");
    fs.release(entry.node, fh).expect("RELEASE");
}
