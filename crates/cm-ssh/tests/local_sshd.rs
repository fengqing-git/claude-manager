//! End-to-end tests against a throwaway local sshd.
//!
//! Start it first, then run the ignored tests:
//!
//! ```sh
//! scripts/ssh-bench/sshd.sh start
//! cargo test -p cm-ssh --test local_sshd -- --ignored
//! scripts/ssh-bench/sshd.sh stop
//! ```
//!
//! The sshd runs as the current user on 127.0.0.1 with its files under
//! /private/tmp/cm-ssh-bench (see the script); nothing touches the user's own SSH setup.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_ssh::{
    ConnectOptions, Connection, Credentials, Error, ExecRequest, Exit, Hop, HostKey, HostKeyCheck,
    Route, Transport,
};

const ROOT: &str = "/private/tmp/cm-ssh-bench";

fn port() -> u16 {
    std::fs::read_to_string(format!("{ROOT}/etc/port"))
        .expect("scripts/ssh-bench/sshd.sh start")
        .trim()
        .parse()
        .unwrap()
}

fn hop(check: HostKeyCheck) -> Hop {
    let key = std::fs::read_to_string(format!("{ROOT}/etc/client_ed25519")).unwrap();
    Hop {
        host: "127.0.0.1".into(),
        port: port(),
        user: whoami(),
        credentials: Credentials::Key(Arc::new(cm_ssh::decode_private_key(&key, None).unwrap())),
        host_key: check,
    }
}

fn host_key() -> HostKey {
    HostKey::parse_openssh(
        &std::fs::read_to_string(format!("{ROOT}/etc/host_ed25519.pub")).unwrap(),
    )
    .unwrap()
}

fn whoami() -> String {
    std::env::var("USER").unwrap()
}

fn route(check: HostKeyCheck) -> Route {
    Route {
        transport: Transport::Direct,
        hops: vec![hop(check)],
    }
}

async fn connect() -> Connection {
    let (connection, _) = Connection::open(
        &route(HostKeyCheck::Expect(host_key())),
        &ConnectOptions::default(),
    )
    .await
    .unwrap();
    connection
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn unknown_host_key_stops_before_sign_in() {
    let error = Connection::open(&route(HostKeyCheck::Unknown), &ConnectOptions::default())
        .await
        .unwrap_err();
    match error {
        Error::HostKeyUnknown { presented } => assert_eq!(presented, host_key()),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn changed_host_key_is_refused() {
    let other =
        HostKey::parse_openssh(&cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "")).unwrap();
    let error = Connection::open(
        &route(HostKeyCheck::Expect(other.clone())),
        &ConnectOptions::default(),
    )
    .await
    .unwrap_err();
    match error {
        Error::HostKeyChanged {
            presented,
            expected,
        } => {
            assert_eq!(presented, host_key());
            assert_eq!(expected, other);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn wrong_key_fails_sign_in() {
    let mut hop = hop(HostKeyCheck::Expect(host_key()));
    hop.credentials = Credentials::Key(Arc::new(cm_ssh::generate_ed25519()));
    let error = Connection::open(
        &Route {
            transport: Transport::Direct,
            hops: vec![hop],
        },
        &ConnectOptions::default(),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, Error::AuthFailed { .. }), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn runs_commands_with_input_and_exit_codes() {
    let connection = connect().await;
    let output = connection
        .exec(ExecRequest {
            command: "cat; echo err >&2; exit 3".into(),
            stdin: Some(Bytes::from_static(b"hello")),
            timeout: Duration::from_secs(10),
            max_output: 1024,
        })
        .await
        .unwrap();
    assert_eq!(output.stdout, b"hello");
    assert_eq!(output.stderr, b"err\n");
    assert_eq!(output.exit, Exit::Code(3));
    assert!(
        connection.cipher().contains("aes128-gcm"),
        "{}",
        connection.cipher()
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn finished_channels_free_their_server_sessions() {
    let connection = connect().await;
    let request = || ExecRequest {
        command: "true".into(),
        stdin: None,
        timeout: Duration::from_secs(10),
        max_output: 64,
    };
    for round in 0..30 {
        connection
            .exec(request())
            .await
            .unwrap_or_else(|error| panic!("exec {round}: {error:?}"));
    }
    for round in 0..30 {
        let mut process = connection
            .spawn("echo hi", None)
            .await
            .unwrap_or_else(|error| panic!("spawn {round}: {error:?}"));
        while process.output.recv().await.is_some() {}
    }
    for round in 0..10 {
        let sftp = connection
            .sftp()
            .await
            .unwrap_or_else(|error| panic!("sftp {round}: {error:?}"));
        sftp.stat("/").await.unwrap();
    }
    // Eight at once still fit under MaxSessions 10 (with the spare).
    let mut running = Vec::new();
    for index in 0..8 {
        running.push(
            connection
                .spawn("sleep 1", None)
                .await
                .unwrap_or_else(|error| panic!("concurrent {index}: {error:?}")),
        );
    }
}

async fn free_sessions(connection: &Connection) -> usize {
    let mut running = Vec::new();
    for _ in 0..10 {
        match connection.spawn("sleep 1", None).await {
            Ok(process) => running.push(process),
            Err(_) => break,
        }
    }
    let count = running.len();
    for mut process in running {
        while process.output.recv().await.is_some() {}
    }
    count
}

fn sync_modes() -> Vec<bool> {
    match std::env::var("SYNC_MODE").as_deref() {
        Ok("sftp") => vec![true],
        Ok("shell") => vec![false],
        _ => vec![true, false],
    }
}

mod transfers {
    use std::path::{Path, PathBuf};

    use cm_ssh::{CopyOptions, Endpoint, copy};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = PathBuf::from(format!("{ROOT}/data/tests/{name}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn pattern(size: usize, seed: u8) -> Vec<u8> {
        (0..size)
            .map(|index| (index as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    fn make_tree(root: &Path) {
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::create_dir_all(root.join("empty")).unwrap();
        for index in 0..50 {
            std::fs::write(
                root.join(format!("a/f{index}")),
                pattern(index * 1000, index as u8),
            )
            .unwrap();
        }
        std::fs::write(root.join("a/b/big"), pattern(20 << 20, 9)).unwrap();
        std::fs::write(root.join("top name with space"), b"x").unwrap();
    }

    fn assert_same_tree(left: &Path, right: &Path) {
        let mut stack = vec![PathBuf::new()];
        let mut count = 0;
        while let Some(relative) = stack.pop() {
            for item in std::fs::read_dir(left.join(&relative)).unwrap() {
                let item = item.unwrap();
                let path = relative.join(item.file_name());
                let other = right.join(&path);
                if item.file_type().unwrap().is_dir() {
                    assert!(other.is_dir(), "{} missing", other.display());
                    stack.push(path);
                } else {
                    assert_eq!(
                        std::fs::read(left.join(&path)).unwrap(),
                        std::fs::read(&other).unwrap(),
                        "{}",
                        path.display()
                    );
                    let (a, b) = (
                        std::fs::metadata(left.join(&path)).unwrap(),
                        std::fs::metadata(&other).unwrap(),
                    );
                    assert_eq!(
                        a.modified()
                            .unwrap()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs(),
                        b.modified()
                            .unwrap()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs(),
                        "mtime of {}",
                        path.display()
                    );
                    count += 1;
                }
            }
        }
        assert!(count > 0);
    }

    async fn machine<'a>(connection: &'a Connection, sftp: bool, path: &Path) -> Endpoint<'a> {
        Endpoint::Machine {
            shell: connection,
            sftp: if sftp {
                vec![connection.clone(), connect().await, connect().await]
            } else {
                vec![]
            },
            path: path.to_str().unwrap().to_owned(),
        }
    }

    fn options() -> CopyOptions {
        CopyOptions {
            verify: true,
            ..CopyOptions::default()
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/ssh-bench/sshd.sh start"]
    async fn files_go_up_and_down_over_sftp_and_streams() {
        let base = scratch("files");
        let connection = connect().await;
        for (index, size) in [0usize, 1, 300_000, 70 << 20].into_iter().enumerate() {
            for sftp in [true, false] {
                let local = base.join(format!("local-{index}-{sftp}"));
                std::fs::write(&local, pattern(size, index as u8)).unwrap();
                let remote = base.join(format!("remote-{index}-{sftp}"));
                let report = copy(
                    Endpoint::Local(local.clone()),
                    machine(&connection, sftp, &remote).await,
                    &options(),
                )
                .await
                .unwrap();
                assert_eq!(report.bytes, size as u64);
                assert_eq!(
                    std::fs::read(&remote).unwrap(),
                    std::fs::read(&local).unwrap()
                );
                let back = base.join(format!("back-{index}-{sftp}"));
                copy(
                    machine(&connection, sftp, &remote).await,
                    Endpoint::Local(back.clone()),
                    &options(),
                )
                .await
                .unwrap();
                assert_eq!(
                    std::fs::read(&back).unwrap(),
                    std::fs::read(&local).unwrap()
                );
                // Again over the existing files, both ways.
                copy(
                    Endpoint::Local(local.clone()),
                    machine(&connection, sftp, &remote).await,
                    &options(),
                )
                .await
                .unwrap();
                copy(
                    machine(&connection, sftp, &remote).await,
                    Endpoint::Local(back.clone()),
                    &options(),
                )
                .await
                .unwrap();
                assert_eq!(
                    std::fs::read(&back).unwrap(),
                    std::fs::read(&local).unwrap()
                );
            }
        }
        let leftovers: Vec<_> = std::fs::read_dir(&base)
            .unwrap()
            .filter_map(|item| {
                let name = item.unwrap().file_name().into_string().unwrap();
                name.contains(".cm-part-").then_some(name)
            })
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/ssh-bench/sshd.sh start"]
    async fn folders_go_up_and_down_as_tar_streams() {
        let base = scratch("folders");
        let source = base.join("source");
        make_tree(&source);
        let connection = connect().await;
        for sftp in [true, false] {
            let remote = base.join(format!("remote-{sftp}"));
            copy(
                Endpoint::Local(source.clone()),
                machine(&connection, sftp, &remote).await,
                &options(),
            )
            .await
            .unwrap();
            assert_same_tree(&source, &remote);
            // Into an existing folder: lands inside it; again: merges.
            let into = base.join(format!("into-{sftp}"));
            std::fs::create_dir_all(&into).unwrap();
            for _ in 0..2 {
                copy(
                    Endpoint::Local(source.clone()),
                    machine(&connection, sftp, &into).await,
                    &options(),
                )
                .await
                .unwrap();
                assert_same_tree(&source, &into.join("source"));
            }
            let back = base.join(format!("back-{sftp}"));
            copy(
                machine(&connection, sftp, &remote).await,
                Endpoint::Local(back.clone()),
                &options(),
            )
            .await
            .unwrap();
            assert_same_tree(&source, &back);
            copy(
                machine(&connection, sftp, &remote).await,
                Endpoint::Local(back.clone()),
                &options(),
            )
            .await
            .unwrap();
            assert_same_tree(&source, &back.join(format!("remote-{sftp}")));
        }
        let packed = base.join("compressed");
        let compressed = CopyOptions {
            compress: true,
            ..options()
        };
        copy(
            Endpoint::Local(source.clone()),
            machine(&connection, true, &packed).await,
            &compressed,
        )
        .await
        .unwrap();
        assert_same_tree(&source, &packed);
        let unpacked = base.join("decompressed");
        copy(
            machine(&connection, true, &packed).await,
            Endpoint::Local(unpacked.clone()),
            &compressed,
        )
        .await
        .unwrap();
        assert_same_tree(&source, &unpacked);
        let relayed = base.join("relayed");
        copy(
            machine(&connection, false, &source).await,
            machine(&connection, true, &relayed).await,
            &CopyOptions::default(),
        )
        .await
        .unwrap();
        assert_same_tree(&source, &relayed);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/ssh-bench/sshd.sh start"]
    async fn sync_sends_only_changes_both_ways() {
        use cm_ssh::{SyncOptions, sync};
        let base = scratch("sync");
        let connection = connect().await;
        for sftp in sync_modes() {
            let source = base.join(format!("source-{sftp}"));
            make_tree(&source);
            std::fs::write(source.join("skip.log"), b"log").unwrap();
            let remote = base.join(format!("remote-{sftp}"));
            let options = SyncOptions {
                delete: true,
                exclude: vec!["*.log".into()],
                ..SyncOptions::default()
            };
            eprintln!("free at start: {}", free_sessions(&connection).await);
            let first = sync(
                Endpoint::Local(source.clone()),
                machine(&connection, sftp, &remote).await,
                &options,
            )
            .await
            .unwrap();
            assert_eq!(first.copied, 52);
            eprintln!("free after first: {}", free_sessions(&connection).await);
            assert!(!remote.join("skip.log").exists());
            let again = sync(
                Endpoint::Local(source.clone()),
                machine(&connection, sftp, &remote).await,
                &options,
            )
            .await
            .unwrap();
            assert_eq!((again.copied, again.unchanged), (0, 52), "{again:?}");
            eprintln!("free after again: {}", free_sessions(&connection).await);
            // Change one, add one, remove one, and leave an extra on the far side.
            std::thread::sleep(std::time::Duration::from_millis(1100));
            std::fs::write(source.join("a/f3"), b"changed").unwrap();
            std::fs::write(source.join("a/new"), b"new").unwrap();
            std::fs::remove_file(source.join("a/f4")).unwrap();
            std::fs::create_dir_all(remote.join("extra/dir")).unwrap();
            std::fs::write(remote.join("extra/dir/x"), b"x").unwrap();
            let dry = sync(
                Endpoint::Local(source.clone()),
                machine(&connection, sftp, &remote).await,
                &SyncOptions {
                    dry_run: true,
                    ..options.clone()
                },
            )
            .await
            .unwrap();
            assert_eq!(dry.copied, 2);
            assert!(
                dry.planned.contains(&"delete a/f4".to_owned()),
                "{:?}",
                dry.planned
            );
            assert!(remote.join("a/f4").exists(), "a dry run changes nothing");
            let third = sync(
                Endpoint::Local(source.clone()),
                machine(&connection, sftp, &remote).await,
                &options,
            )
            .await
            .unwrap();
            assert_eq!((third.copied, third.deleted), (2, 4), "{third:?}");
            assert!(!remote.join("extra").exists());
            std::fs::remove_file(source.join("skip.log")).unwrap();
            assert_same_tree(&source, &remote);
            std::fs::write(source.join("skip.log"), b"log").unwrap();
            let back = base.join(format!("back-{sftp}"));
            eprintln!(
                "open channels before sync down: {}",
                connection.open_channels()
            );
            let down = sync(
                machine(&connection, sftp, &remote).await,
                Endpoint::Local(back.clone()),
                &options,
            )
            .await
            .unwrap();
            assert_eq!(down.copied, 52);
            eprintln!("free after down: {}", free_sessions(&connection).await);
            assert_same_tree(&remote, &back);
            let checked = sync(
                machine(&connection, sftp, &remote).await,
                Endpoint::Local(back.clone()),
                &SyncOptions {
                    checksum: true,
                    ..options.clone()
                },
            )
            .await
            .unwrap();
            assert_eq!((checked.copied, checked.unchanged), (0, 52));
        }
    }

    /// Whether `folder` is on a file system that ignores case, as the Mac's own disk does.
    fn ignores_case(folder: &Path) -> bool {
        let probe = folder.join("case-probe");
        std::fs::write(&probe, b"").unwrap();
        let ignores = folder.join("CASE-PROBE").exists();
        std::fs::remove_file(&probe).unwrap();
        ignores
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/ssh-bench/sshd.sh start"]
    async fn sync_with_delete_keeps_a_file_renamed_only_in_case() {
        use cm_ssh::{SyncOptions, sync};
        let base = scratch("sync-case");
        if !ignores_case(&base) {
            eprintln!("skipped: {} tells case apart", base.display());
            return;
        }
        let connection = connect().await;
        let options = SyncOptions {
            delete: true,
            ..SyncOptions::default()
        };
        for sftp in sync_modes() {
            // Up to a server whose disk ignores case, as Windows' does.
            let here = base.join(format!("here-{sftp}"));
            let there = base.join(format!("there-{sftp}"));
            std::fs::create_dir_all(here.join("docs")).unwrap();
            std::fs::write(here.join("docs/README.md"), b"old").unwrap();
            let up = || async {
                sync(
                    Endpoint::Local(here.clone()),
                    machine(&connection, sftp, &there).await,
                    &options,
                )
                .await
                .unwrap()
            };
            up().await;
            std::fs::rename(here.join("docs/README.md"), here.join("docs/Readme.md")).unwrap();
            std::fs::write(here.join("docs/Readme.md"), b"renamed here").unwrap();
            let report = up().await;
            assert_eq!((report.copied, report.deleted), (1, 0), "{report:?}");
            assert_eq!(
                std::fs::read(there.join("docs/readme.md")).unwrap(),
                b"renamed here"
            );

            // Down to this computer's disk.
            let back = base.join(format!("back-{sftp}"));
            let down = || async {
                sync(
                    machine(&connection, sftp, &there).await,
                    Endpoint::Local(back.clone()),
                    &options,
                )
                .await
                .unwrap()
            };
            down().await;
            std::fs::rename(there.join("docs/readme.md"), there.join("docs/README.MD")).unwrap();
            std::fs::write(there.join("docs/README.MD"), b"renamed on the server").unwrap();
            let report = down().await;
            assert_eq!((report.copied, report.deleted), (1, 0), "{report:?}");
            assert_eq!(
                std::fs::read(back.join("docs/readme.md")).unwrap(),
                b"renamed on the server"
            );
        }
    }
}
