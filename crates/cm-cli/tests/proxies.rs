//! `cm proxy add --link -` without a terminal, against an in-process daemon. The link comes on
//! stdin and must never be shown.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::{TestDaemon, output};

const STEP: Duration = Duration::from_millis(10);
const SECRET: &str = "S3cret-pass";

async fn add_with_stdin(
    daemon: &TestDaemon,
    project: &tempfile::TempDir,
    input: &[u8],
) -> std::process::Output {
    let mut command = daemon.cm(project.path());
    command
        .args(["proxy", "add", "linked", "--link", "-"])
        .write_stdin(input.to_vec());
    output(command).await
}

fn assert_secret_hidden(result: &std::process::Output) {
    for stream in [&result.stdout, &result.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(!text.contains(SECRET), "{text}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adds_a_proxy_from_a_link_on_stdin() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let link = format!("socks5://alice:{SECRET}@127.0.0.1:1081\n");
    let added = add_with_stdin(&daemon, &project, link.as_bytes()).await;
    assert_eq!(added.status.code(), Some(0), "{added:?}");
    assert_eq!(
        String::from_utf8_lossy(&added.stdout),
        "Added proxy server linked (127.0.0.1:1081).\n"
    );
    assert_secret_hidden(&added);

    let mut command = daemon.cm(project.path());
    command.args(["proxy", "list"]);
    let listed = output(command).await;
    assert_eq!(listed.status.code(), Some(0), "{listed:?}");
    let table = String::from_utf8_lossy(&listed.stdout);
    let cells = |name: &str| -> Vec<String> {
        table
            .lines()
            .find(|line| line.starts_with(name))
            .unwrap_or_else(|| panic!("no {name} in {table}"))
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        cells("NAME"),
        ["NAME", "PROTOCOL", "ADDRESS", "PASSWORD", "ACCOUNTS"]
    );
    assert_eq!(
        cells("linked"),
        ["linked", "SOCKS5", "127.0.0.1:1081", "yes", "—"]
    );
    assert_eq!(
        cells("fake"),
        ["fake", "SOCKS5", "127.0.0.1:1080", "no", "claude1"]
    );
    assert_secret_hidden(&listed);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_the_daemon_cannot_read_is_refused_without_showing_it() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let refused = add_with_stdin(&daemon, &project, format!("nonsense:{SECRET}").as_bytes()).await;
    assert_eq!(refused.status.code(), Some(125), "{refused:?}");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("This proxy link can’t be used"), "{stderr}");
    assert_secret_hidden(&refused);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn empty_or_oversized_input_is_refused_before_the_daemon_sees_it() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let empty = add_with_stdin(&daemon, &project, b"\n  \n").await;
    assert_eq!(empty.status.code(), Some(125), "{empty:?}");
    assert!(String::from_utf8_lossy(&empty.stderr).contains("No proxy link was given"));

    let mut oversized = format!("ss://{SECRET}").into_bytes();
    oversized.resize(64 * 1024, b'a');
    let refused = add_with_stdin(&daemon, &project, &oversized).await;
    assert_eq!(refused.status.code(), Some(125), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("at most 16 KB"));
    assert_secret_hidden(&refused);

    // A link where the address goes is not repeated back either.
    let mut command = daemon.cm(project.path());
    command.args([
        "proxy",
        "add",
        "linked",
        &format!("vless://{SECRET}@example.com:443"),
    ]);
    let mistaken = output(command).await;
    assert_eq!(mistaken.status.code(), Some(125), "{mistaken:?}");
    assert!(String::from_utf8_lossy(&mistaken.stderr).contains("--link -"));
    assert_secret_hidden(&mistaken);

    let mut command = daemon.cm(project.path());
    command.args(["proxy", "list"]);
    let listed = output(command).await;
    assert!(!String::from_utf8_lossy(&listed.stdout).contains("linked"));
    daemon.stop().await;
}
