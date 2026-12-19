//! What a guest can make the server hold open is a small, fixed share of the Mac's file table:
//! many lookups cost no more than the cache, open handles stop at the budget, and the process
//! cannot raise its limit again.
//!
//! The limit is per process, so each real test runs in a child of this test binary.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::process::Command;

use nix::sys::resource::{Resource, getrlimit};
use support::open;

const EMFILE: i32 = 24;
const FD_LIMIT: u64 = 1024;
const DIRECTORIES: usize = 60;
const FILES_PER_DIRECTORY: usize = 50;

fn run_child(name: &str, fd_limit: Option<u64>) {
    let executable = std::env::current_exe().expect("test binary");
    let limit = fd_limit.map_or(String::new(), |limit| format!("ulimit -n {limit} && "));
    let script = format!(r#"{limit}exec "$0" --exact {name} --ignored --test-threads 1"#);
    let output = Command::new("/bin/sh")
        .args(["-c", &script])
        .arg(executable)
        .output()
        .expect("run the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "child failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("1 passed"),
        "the child did not run: {stdout}"
    );
}

/// Descriptors this process has open, as `/dev/fd` lists them (less the one reading it).
fn open_fds() -> usize {
    fs::read_dir("/dev/fd").expect("list /dev/fd").count() - 1
}

fn sysctl(name: &str) -> u64 {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", name])
        .output()
        .expect("sysctl");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("a number")
}

#[test]
fn the_server_caps_its_own_limit_below_the_system_table() {
    run_child("fd_cap_child", None);
}

#[test]
#[ignore = "run by the_server_caps_its_own_limit_below_the_system_table"]
fn fd_cap_child() {
    let _session = support::one_share();
    let (soft, hard) = getrlimit(Resource::RLIMIT_NOFILE).expect("getrlimit");
    let max_files = sysctl("kern.maxfiles");
    assert_eq!(soft, hard, "the hard limit is lowered too");
    assert!(
        soft * 8 <= max_files,
        "{soft} is more than an eighth of {max_files}"
    );

    // What the server starts later (QEMU) cannot go past it either.
    let output = Command::new("/bin/sh")
        .args(["-c", "ulimit -Hn"])
        .output()
        .expect("child shell");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        hard.to_string()
    );
}

#[test]
fn a_guest_cannot_make_the_server_hold_more_than_its_budget() {
    run_child("fd_bound_child", Some(FD_LIMIT));
}

#[test]
#[ignore = "run by a_guest_cannot_make_the_server_hold_more_than_its_budget"]
fn fd_bound_child() {
    let (fs, folder, root) = support::one_share();
    for directory in 0..DIRECTORIES {
        let path = folder.join(&format!("d{directory}"));
        fs::create_dir(&path).expect("mkdir");
        for file in 0..FILES_PER_DIRECTORY {
            fs::write(path.join(format!("f{file}")), b"data").expect("write");
        }
    }
    let baseline = open_fds();

    // Every name looked up, listed and read once, and none forgotten, as a guest walking a tree.
    let mut files = Vec::new();
    for directory in 0..DIRECTORIES {
        let node = fs
            .lookup(root, &format!("d{directory}"))
            .expect("LOOKUP")
            .node;
        let fh = fs.open_dir(node).expect("OPENDIR");
        let listing = fs
            .read_dir_plus(node, fh, 0, 64 << 10)
            .expect("READDIRPLUS");
        assert_eq!(listing.len(), FILES_PER_DIRECTORY + 2);
        fs.release_dir(node, fh).expect("RELEASEDIR");
        for file in 0..FILES_PER_DIRECTORY {
            let file = fs.lookup(node, &format!("f{file}")).expect("LOOKUP").node;
            fs.get_attr(file).expect("GETATTR");
            let fh = fs.open(file, open::RDONLY).expect("OPEN");
            assert_eq!(fs.read(file, fh, 0, 16).expect("READ"), b"data");
            fs.release(file, fh).expect("RELEASE");
            files.push(file);
        }
    }
    let walked = open_fds() - baseline;
    assert!(
        walked <= (FD_LIMIT / 4) as usize,
        "{walked} fds held for {} nodes",
        files.len()
    );

    // Files held open until refused: the budget runs out well before the process limit.
    let mut held = Vec::new();
    for &file in &files {
        match fs.open(file, open::RDONLY) {
            Ok(fh) => held.push((file, fh)),
            Err(error) => {
                assert_eq!(error, EMFILE);
                break;
            }
        }
    }
    let at_cap = open_fds();
    assert!(held.len() >= 256, "only {} files open", held.len());
    assert!(
        (at_cap as u64) < FD_LIMIT - 128,
        "{at_cap} fds open with {} files held",
        held.len()
    );

    // At the cap the guest can still find, list the attributes of and walk to everything.
    let fresh = folder.join("fresh");
    fs::create_dir(&fresh).expect("mkdir");
    fs::write(fresh.join("late"), b"late").expect("write");
    let fresh = fs.lookup(root, "fresh").expect("LOOKUP at the cap").node;
    let late = fs.lookup(fresh, "late").expect("LOOKUP at the cap").node;
    assert_eq!(fs.get_attr(late).expect("GETATTR at the cap").size, 4);
    assert_eq!(fs.open_dir(fresh), Err(EMFILE));

    for (file, fh) in held.drain(..) {
        fs.release(file, fh).expect("RELEASE");
    }

    // Directories not listed yet cost two descriptors each, and stop at the same budget.
    let mut directories = Vec::new();
    for directory in 0..DIRECTORIES {
        let node = fs
            .lookup(root, &format!("d{directory}"))
            .expect("LOOKUP")
            .node;
        let parent = folder.join(&format!("d{directory}"));
        for index in 0..FILES_PER_DIRECTORY {
            let name = format!("sub{index}");
            fs::create_dir(parent.join(&name)).expect("mkdir");
            let sub = fs.lookup(node, &name).expect("LOOKUP").node;
            match fs.open_dir(sub) {
                Ok(fh) => directories.push((sub, fh)),
                Err(error) => {
                    assert_eq!(error, EMFILE);
                    break;
                }
            }
        }
        if directories.len() % FILES_PER_DIRECTORY != 0 {
            break;
        }
    }
    let at_cap = open_fds();
    assert!(
        directories.len() >= 128,
        "only {} directories open",
        directories.len()
    );
    assert!(
        (at_cap as u64) < FD_LIMIT - 128,
        "{at_cap} fds open with {} directories held",
        directories.len()
    );
    assert!(fs.get_attr(late).is_ok(), "GETATTR at the cap");

    for (directory, fh) in directories {
        fs.release_dir(directory, fh).expect("RELEASEDIR");
    }
    let fh = fs.open(late, open::RDONLY).expect("OPEN after the release");
    fs.release(late, fh).expect("RELEASE");
}
