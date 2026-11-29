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
const CHILD_TEST: &str = "fd_limit_child";

#[test]
fn running_out_of_fds_fails_cleanly_and_recovers() {
    let executable = std::env::current_exe().expect("test binary");
    let script = format!(r#"ulimit -n {FD_LIMIT} && exec "$0" --exact {CHILD_TEST} --ignored"#);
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

/// Run by the test above, with the limit in place.
#[test]
#[ignore = "run by running_out_of_fds_fails_cleanly_and_recovers, under a lowered fd limit"]
fn fd_limit_child() {
    let (fs, folder, root) = support::one_share();

    // Regular files use one fd per handle, directories two. Hold directories until refused.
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
