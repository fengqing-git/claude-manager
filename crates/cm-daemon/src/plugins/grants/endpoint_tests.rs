//! Who gets in through a session's endpoint, over a real one.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use cm_platform::ipc;
use pretty_assertions::assert_eq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::MAX_CONNECTIONS;
use super::super::tests::{PLUGIN, Setup, setup};
use super::*;

fn endpoint(setup: &Setup, grant: &str) -> PathBuf {
    setup.desk.endpoint(grant.parse().unwrap())
}

/// Says hello and is welcomed; the connection, or `None` when it was closed instead.
async fn enter(path: &Path) -> Option<Stream> {
    let mut stream = ipc::connect(path).await.unwrap();
    let _ = stream.write_all(b"h").await;
    let mut answer = [0; 1];
    matches!(stream.read(&mut answer).await, Ok(1)).then(|| {
        assert_eq!(&answer, b"k");
        stream
    })
}

async fn is_over(stream: &mut Stream) -> bool {
    matches!(stream.read(&mut [0; 1]).await, Ok(0) | Err(_))
}

#[tokio::test]
async fn the_plugins_program_comes_in_until_the_session_is_over() {
    let setup = setup();
    let grant = setup.allowed();
    let path = endpoint(&setup, &grant);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let mut first = enter(&path).await.expect("the program gets in");
    let mut second = enter(&path).await.expect("and again");
    first.write_all(b"ar").await.unwrap();
    let mut answers = [0; 2];
    first.read_exact(&mut answers).await.unwrap();
    assert_eq!(&answers, b"ax", "what is refused goes no further");
    assert_eq!(
        setup.desk.told(),
        ["asking", "waiting", "active+"],
        "the second changes nothing"
    );

    setup.grants.end_for(PLUGIN, &grant).await.unwrap();
    // By the time the plugin hears that it is over, all of it is gone.
    assert!(!path.exists());
    assert!(ipc::connect(&path).await.is_err());
    assert!(is_over(&mut first).await && is_over(&mut second).await);
    assert_eq!(setup.desk.row().connections, 2);
}

#[tokio::test]
async fn every_other_program_is_turned_away() {
    let real = setup().program.unwrap();
    let another_pid = ProcessIdentity {
        pid: real.pid + 1,
        ..real.clone()
    };
    // The same number, given to a later program.
    let later = ProcessIdentity {
        start_time_us: real.start_time_us - 1,
        ..real.clone()
    };
    let another_file = ProcessIdentity {
        executable: PathBuf::from("/usr/bin/true"),
        ..real
    };
    for program in [another_pid, later, another_file] {
        let mut setup = setup();
        setup.program = Some(program.clone());
        let grant = setup.allowed();
        let entered = enter(&endpoint(&setup, &grant)).await;
        assert!(entered.is_none(), "{program:?}");
        assert_eq!(setup.desk.told(), ["asking", "waiting"]);
        setup.grants.end_for(PLUGIN, &grant).await.unwrap();
        assert_eq!(setup.desk.row().connections, 0);
    }
}

#[tokio::test]
async fn it_takes_so_many_connections_and_no_more() {
    let setup = setup();
    let grant = setup.allowed();
    let path = endpoint(&setup, &grant);
    let mut inside = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        inside.push(enter(&path).await.expect("there is room"));
    }
    assert!(enter(&path).await.is_none());
    inside.pop();
    // Its place is free as soon as the daemon notices.
    let mut again = None;
    for _ in 0..500 {
        again = enter(&path).await;
        if again.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(again.is_some());
}
