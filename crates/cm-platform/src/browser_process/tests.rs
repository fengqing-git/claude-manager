use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use super::*;

fn wait(child: &BrowserChild) -> BrowserExit {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        assert!(Instant::now() < deadline, "owned child did not exit");
        std::thread::yield_now();
    }
}

#[test]
fn passes_only_explicit_descriptors_environment_and_directory() {
    let directory = tempfile::tempdir().unwrap();
    let (mut reader, writer) = UnixStream::pair().unwrap();
    let (source, _peer) = UnixStream::pair().unwrap();
    let unrelated = super::ipc::inheritable_test_descriptor(source.as_fd()).unwrap();
    let target = 9;
    let arguments = [
        OsString::from("-c"),
        OsString::from(format!(
            "test ! -e /dev/fd/{} && test \"$CM_BROWSER_TEST\" = yes && test -z \"$PATH_FROM_PARENT\" && pwd >&{}",
            unrelated.as_raw_fd(),
            target
        )),
    ];
    let descriptors = [(writer.as_fd(), target)];
    let environment = [(OsString::from("CM_BROWSER_TEST"), OsString::from("yes"))];
    let child = spawn_browser_child(&BrowserSpawn {
        program: Path::new("/bin/sh"),
        arguments: &arguments,
        environment: &environment,
        directory: Some(directory.path()),
        descriptors: &descriptors,
        process_group: None,
        disclaim_responsibility: false,
        cpu_mitigations: false,
    })
    .unwrap();
    drop(writer);
    reader
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut output = String::new();
    reader.read_to_string(&mut output).unwrap();
    assert_eq!(
        wait(&child),
        BrowserExit {
            code: Some(0),
            signal: None
        }
    );
    assert_eq!(
        output.trim(),
        directory.path().canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(
        child.signal(true).unwrap(),
        Some(BrowserExit {
            code: Some(0),
            signal: None
        })
    );
}

#[test]
fn receives_owned_close_on_exec_descriptors() {
    let (sender, receiver) = UnixStream::pair().unwrap();
    let (mut data, passed) = UnixStream::pair().unwrap();
    send_with_fds(sender.as_fd(), b"frame", &[passed.as_fd()]).unwrap();
    let mut frame = [0; 5];
    let (size, descriptors) = receive_with_fds(receiver.as_fd(), &mut frame).unwrap();
    assert_eq!(size, 5);
    assert_eq!(&frame, b"frame");
    assert_eq!(descriptors.len(), 1);
    let flags = nix::fcntl::fcntl(&descriptors[0], nix::fcntl::FcntlArg::F_GETFD).unwrap();
    assert_ne!(flags & nix::fcntl::FdFlag::FD_CLOEXEC.bits(), 0);
    let mut stream = UnixStream::from(descriptors.into_iter().next().unwrap());
    stream.write_all(b"owned").unwrap();
    let mut result = [0; 5];
    data.read_exact(&mut result).unwrap();
    assert_eq!(&result, b"owned");
}

#[test]
fn rejects_aliased_targets_and_oversized_arguments_before_spawn() {
    let (socket, _peer) = UnixStream::pair().unwrap();
    let duplicate = [(socket.as_fd(), 5), (socket.as_fd(), 5)];
    let mut spec = BrowserSpawn {
        program: Path::new("/bin/sh"),
        arguments: &[],
        environment: &[],
        directory: None,
        descriptors: &duplicate,
        process_group: None,
        disclaim_responsibility: false,
        cpu_mitigations: false,
    };
    assert!(spawn_browser_child(&spec).is_err());
    let arguments = [OsString::from("x".repeat(65537))];
    spec.descriptors = &[];
    spec.arguments = &arguments;
    assert!(spawn_browser_child(&spec).is_err());
}

#[test]
fn termination_is_limited_to_the_owned_child_and_exit_is_cached() {
    let arguments = [OsString::from("30")];
    let spec = BrowserSpawn {
        program: Path::new("/bin/sleep"),
        arguments: &arguments,
        environment: &[],
        directory: None,
        descriptors: &[],
        process_group: None,
        disclaim_responsibility: false,
        cpu_mitigations: false,
    };
    let child = spawn_browser_child(&spec).unwrap();
    assert_eq!(child.try_wait().unwrap(), None);
    child.signal(true).unwrap();
    let status = wait(&child);
    assert_eq!(status.signal, Some(9));
    for _ in 0..3 {
        assert_eq!(child.try_wait().unwrap(), Some(status));
        assert_eq!(child.signal(false).unwrap(), Some(status));
    }
}

#[test]
fn native_browser_spawn_supports_responsibility_and_cpu_mitigations() {
    let child = spawn_browser_child(&BrowserSpawn {
        program: Path::new("/usr/bin/true"),
        arguments: &[],
        environment: &[],
        directory: None,
        descriptors: &[],
        process_group: Some(0),
        disclaim_responsibility: true,
        cpu_mitigations: true,
    })
    .unwrap();
    assert_eq!(
        wait(&child),
        BrowserExit {
            code: Some(0),
            signal: None
        }
    );
}

#[test]
fn oversized_rights_are_closed_before_the_frame_is_rejected() {
    use nix::sys::socket::{ControlMessage, MsgFlags, sendmsg};
    use std::fs::File;
    use std::io::IoSlice;
    use std::os::unix::fs::MetadataExt;

    let (sender, receiver) = UnixStream::pair().unwrap();
    let file = tempfile::tempfile().unwrap();
    let identity = file.metadata().unwrap();
    let count = || {
        let paths: Vec<_> = std::fs::read_dir("/dev/fd")
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        paths
            .into_iter()
            .filter_map(|path| File::open(path).ok())
            .filter_map(|file| file.metadata().ok())
            .filter(|metadata| metadata.dev() == identity.dev() && metadata.ino() == identity.ino())
            .count()
    };
    let before = count();
    let raw = vec![file.as_raw_fd(); 200];
    sendmsg::<()>(
        sender.as_raw_fd(),
        &[IoSlice::new(b"x")],
        &[ControlMessage::ScmRights(&raw)],
        MsgFlags::empty(),
        None,
    )
    .unwrap();
    assert!(receive_with_fds(receiver.as_fd(), &mut [0; 1]).is_err());
    assert_eq!(
        count(),
        before,
        "received descriptors leaked from the rejected frame"
    );
}
