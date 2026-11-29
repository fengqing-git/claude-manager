//! The SFTP client against the system `sftp-server` over pipes (no SSH in between), so the
//! pipelining, id matching and bulk paths run against the real OpenSSH implementation.
//! Skipped where `/usr/libexec/sftp-server` (or `/usr/lib/openssh/sftp-server`) is missing.

// The test starts the system sftp-server directly; nothing secret is around to leak.
#![allow(clippy::disallowed_methods)]

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use bytes::Bytes;

use super::session::Session;
use super::{FileAttributes, Sftp};
use crate::transfer::Progress;

const SERVERS: &[&str] = &["/usr/libexec/sftp-server", "/usr/lib/openssh/sftp-server"];

struct Server {
    sftp: Sftp,
    _child: tokio::process::Child,
}

async fn server() -> Option<Server> {
    let program = SERVERS.iter().find(|path| Path::new(path).exists())?;
    let mut child = tokio::process::Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let input = child.stdin.take()?;
    let output = child.stdout.take()?;
    let session = Session::over_stream(Box::new(output), Box::new(input))
        .await
        .ok()?;
    Some(Server {
        sftp: Sftp { session },
        _child: child,
    })
}

fn pattern(size: usize) -> Vec<u8> {
    (0..size)
        .map(|index| (index * 7 + index / 251) as u8)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn file_operations_round_trip() {
    let Some(server) = server().await else { return };
    let sftp = &server.sftp;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().to_str().unwrap().to_owned();
    let data = Bytes::from(pattern(3 * 1024 * 1024 + 17));
    let file = format!("{base}/f.bin");
    sftp.write_file(&file, data.clone()).await.unwrap();
    assert_eq!(sftp.read_file(&file, 8 << 20).await.unwrap(), data);
    assert!(sftp.read_file(&file, 1024).await.is_err(), "size cap");
    let attributes = sftp.stat(&file).await.unwrap();
    assert_eq!(attributes.size, Some(data.len() as u64));
    assert!(attributes.is_file());
    sftp.mkdir(&format!("{base}/d"), Some(0o755)).await.unwrap();
    sftp.rename(&file, &format!("{base}/d/g.bin"))
        .await
        .unwrap();
    // Replacing an existing name works (posix-rename).
    sftp.write_file(&file, Bytes::from_static(b"new"))
        .await
        .unwrap();
    sftp.rename(&file, &format!("{base}/d/g.bin"))
        .await
        .unwrap();
    assert_eq!(
        sftp.read_file(&format!("{base}/d/g.bin"), 16)
            .await
            .unwrap(),
        b"new"
    );
    sftp.setstat(
        &format!("{base}/d/g.bin"),
        &FileAttributes {
            mtime: Some(1_000_000),
            atime: Some(1_000_000),
            permissions: Some(0o640),
            ..FileAttributes::default()
        },
    )
    .await
    .unwrap();
    let changed = sftp.lstat(&format!("{base}/d/g.bin")).await.unwrap();
    assert_eq!(
        (changed.mtime, changed.permissions.map(|mode| mode & 0o777)),
        (Some(1_000_000), Some(0o640))
    );
    let entries = sftp.read_dir(&format!("{base}/d")).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "g.bin");
    assert!(
        sftp.realpath(&format!("{base}/d/../d"))
            .await
            .unwrap()
            .ends_with("/d")
    );
    assert!(super::is_not_found(
        &sftp.stat(&format!("{base}/missing")).await.unwrap_err()
    ));
    sftp.remove(&format!("{base}/d/g.bin")).await.unwrap();
    sftp.rmdir(&format!("{base}/d")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn many_requests_in_flight_get_their_own_replies() {
    let Some(server) = server().await else { return };
    let dir = tempfile::tempdir().unwrap();
    for index in 0..40 {
        std::fs::write(dir.path().join(format!("f{index}")), vec![0u8; index]).unwrap();
    }
    let stats = (0..400).map(|index| {
        let path = dir
            .path()
            .join(format!("f{}", index % 40))
            .display()
            .to_string();
        let sftp = server.sftp.clone();
        async move { (index % 40, sftp.stat(&path).await) }
    });
    for (index, result) in futures::future::join_all(stats).await {
        assert_eq!(result.unwrap().size, Some(index as u64));
    }
    // A directory with more entries than one READDIR reply carries.
    for index in 0..500 {
        std::fs::write(dir.path().join(format!("many{index:03}")), b"").unwrap();
    }
    let listed = server
        .sftp
        .read_dir(dir.path().to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(listed.len(), 540);
}

#[tokio::test(flavor = "multi_thread")]
async fn pipelined_bulk_transfers_keep_every_byte_in_place() {
    let (Some(first), Some(second)) = (server().await, server().await) else {
        return;
    };
    let sessions = [first.sftp.clone(), second.sftp.clone()];
    let dir = tempfile::tempdir().unwrap();
    let data = pattern(20 * 1024 * 1024 + 4097);
    let source = dir.path().join("source");
    std::fs::write(&source, &data).unwrap();
    let progress = Arc::new(Progress::default());
    let target = dir.path().join("uploaded");
    let local = crate::transfer::file::LocalFile {
        file: std::fs::File::open(&source).unwrap(),
        size: data.len() as u64,
        mode: 0o640,
        mtime: 1_234_567,
    };
    crate::transfer::file::upload(local, &sessions, target.to_str().unwrap(), &progress)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), data);
    let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(leftovers, 2, "no temporary file left behind");
    let downloaded = dir.path().join("downloaded");
    let file = std::fs::File::create(&downloaded).unwrap();
    crate::transfer::file::download(
        &sessions,
        target.to_str().unwrap(),
        data.len() as u64,
        file,
        &progress,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&downloaded).unwrap(), data);
    assert_eq!(
        progress.bytes.load(std::sync::atomic::Ordering::Relaxed),
        2 * data.len() as u64
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_server_fails_waiting_requests() {
    let Some(mut server) = server().await else {
        return;
    };
    server._child.kill().await.unwrap();
    let error = server.sftp.stat("/").await.unwrap_err();
    assert!(matches!(error, crate::error::Error::Closed), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_the_server_limits() {
    let Some(server) = server().await else { return };
    let limits = server.sftp.limits().await;
    eprintln!(
        "limits: {limits:?}, extensions: {:?}",
        server.sftp.session.extensions
    );
    assert!(limits.read >= 32 * 1024 && limits.write >= 32 * 1024);
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_move_over_sftp_alone() {
    let (Some(first), Some(second)) = (server().await, server().await) else {
        return;
    };
    let sessions = [first.sftp.clone(), second.sftp.clone()];
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let source = base.join("source");
    for index in 0..40 {
        let folder = source.join(format!("d{}/e{}", index % 4, index % 3));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("f{index}")), pattern(index * 997)).unwrap();
    }
    let progress = Arc::new(Progress::default());
    let entries = crate::transfer::safe_fs::Tree::open(&source)
        .unwrap()
        .walk()
        .unwrap();
    let remote = base.join("remote");
    crate::transfer::sftp_tree::upload(
        &source,
        &entries,
        &sessions,
        remote.to_str().unwrap(),
        &progress,
    )
    .await
    .unwrap();
    let listed = crate::transfer::listing::walk(&first.sftp, remote.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(listed.len(), entries.len());
    let back = base.join("back");
    std::fs::create_dir_all(&back).unwrap();
    let tree = crate::transfer::safe_fs::Tree::open(&back).unwrap();
    crate::transfer::sftp_tree::download(
        &sessions,
        remote.to_str().unwrap(),
        &listed,
        tree,
        &progress,
    )
    .await
    .unwrap();
    for entry in entries
        .iter()
        .filter(|entry| entry.kind == crate::transfer::safe_fs::Kind::File)
    {
        assert_eq!(
            std::fs::read(back.join(&entry.path)).unwrap(),
            std::fs::read(source.join(&entry.path)).unwrap(),
            "{}",
            entry.path
        );
    }
}
