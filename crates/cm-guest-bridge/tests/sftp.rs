#![allow(clippy::unwrap_used)]
#![cfg(feature = "host")]
mod common;
use cm_guest_bridge::sftp::{SharedDirectory, SharedRoots};
use common::{Client, fields, status};
use std::sync::Arc;

fn setup() -> (tempfile::TempDir, std::path::PathBuf, Arc<SharedRoots>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let roots = Arc::new(SharedRoots::default());
    roots
        .replace(vec![SharedDirectory {
            key: "p".into(),
            path: root.clone(),
            read_only: false,
            conversations: None,
        }])
        .unwrap();
    (temp, root, roots)
}
#[tokio::test]
async fn real_files_are_live_and_handles_are_revoked_on_policy_change() {
    let (_temp, path, roots) = setup();
    let mut client = Client::new(roots.clone()).await;
    let handle = client.open("/p/file", 1 | 2 | 8 | 32).await;
    assert_eq!(client.write(&handle, b"hello").await, 0);
    assert_eq!(std::fs::read(path.join("file")).unwrap(), b"hello");
    std::fs::write(path.join("file"), b"changed by host").unwrap();
    let got = client.read(&handle).await;
    assert_eq!(got[0], 103);
    assert_eq!(&got[9..], b"changed by host");
    roots
        .replace(vec![SharedDirectory {
            key: "p".into(),
            path: path.clone(),
            read_only: true,
            conversations: None,
        }])
        .unwrap();
    assert_eq!(client.write(&handle, b"forbidden").await, 3);
    let handle = client.open("/p/file", 1).await;
    roots.replace(vec![]).unwrap();
    assert_eq!(status(&client.read(&handle).await), 3);
    assert_eq!(
        std::fs::read(path.join("file")).unwrap(),
        b"changed by host"
    );
}
/// Linux mounts the shares while it boots, before anybody knows whose disk it runs from.
#[tokio::test]
async fn closed_roots_show_and_change_nothing_until_they_are_opened() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap();
    std::fs::write(path.join("file"), b"shared").unwrap();
    let share = |key: &str| SharedDirectory {
        key: key.into(),
        path: path.clone(),
        read_only: false,
        conversations: None,
    };
    let roots = Arc::new(SharedRoots::closed(Vec::new()));
    roots.replace(vec![share("p")]).unwrap();
    let mut client = Client::new(roots.clone()).await;
    assert_eq!(client.on_path(17, "/").await, 0, "the mount itself works");
    for _ in 0..2 {
        assert_eq!(client.list("/").await, Ok(Vec::new()));
        assert_eq!(client.list("/p").await, Err(2));
        assert_eq!(client.on_path(17, "/p").await, 2);
        assert_eq!(client.on_path(17, "/p/file").await, 2);
        assert_eq!(client.try_open("/p/file", 1).await, 2);
        assert_eq!(client.try_open("/p/new", 2 | 8).await, 2);
        assert_eq!(client.mkdir("/p/folder").await, 2);
        assert_eq!(client.rename("/p/file", "/p/gone").await, 2);
        assert_eq!(client.on_path(13, "/p/file").await, 2);
        // A change of the shares opens nothing.
        roots.replace(vec![share("p"), share("q")]).unwrap();
    }
    assert_eq!(std::fs::read(path.join("file")).unwrap(), b"shared");
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 1);

    let early = client.call(11, fields(&[b"/"])).await;
    assert_eq!(early[0], 102);
    roots.open();
    assert_eq!(client.list("/").await.unwrap(), ["p", "q"]);
    let handle = client.open("/p/file", 1).await;
    assert_eq!(&client.read(&handle).await[9..], b"shared");
    let early = client.call(12, fields(&[&early[9..]])).await;
    assert_eq!(status(&early), 3, "a listing from before is out of date");
    roots.open();
    assert_eq!(&client.read(&handle).await[9..], b"shared");
    roots.replace(vec![share("p")]).unwrap();
    assert_eq!(client.list("/").await.unwrap(), ["p"], "open for good");
}
#[tokio::test]
async fn atomic_replacement_and_path_traversal_use_only_the_selected_root() {
    let (_temp, path, roots) = setup();
    std::fs::write(path.join("a"), b"new").unwrap();
    std::fs::write(path.join("b"), b"old").unwrap();
    let mut client = Client::new(roots).await;
    let reply = client
        .call(
            200,
            fields(&[b"posix-rename@openssh.com", b"/p/a", b"/p/b"]),
        )
        .await;
    assert_eq!(status(&reply), 0);
    assert_eq!(std::fs::read(path.join("b")).unwrap(), b"new");
    let reply = client.call(17, fields(&[b"/p/../../outside"])).await;
    assert_ne!(status(&reply), 0);
    let reply = client
        .call(17, fields(&[b"/p/file:alternate-stream"]))
        .await;
    assert_ne!(status(&reply), 0);
}

#[tokio::test]
async fn plain_rename_moves_into_subfolders_but_never_overwrites() {
    let (_temp, path, roots) = setup();
    std::fs::create_dir(path.join("sub")).unwrap();
    std::fs::write(path.join("a"), b"moved").unwrap();
    std::fs::write(path.join("kept"), b"kept").unwrap();
    let mut client = Client::new(roots).await;
    let reply = client.call(18, fields(&[b"/p/a", b"/p/sub/b"])).await;
    assert_eq!(status(&reply), 0);
    assert_eq!(std::fs::read(path.join("sub/b")).unwrap(), b"moved");
    assert!(!path.join("a").exists());
    let reply = client.call(18, fields(&[b"/p/sub/b", b"/p/kept"])).await;
    assert_ne!(status(&reply), 0);
    assert_eq!(std::fs::read(path.join("kept")).unwrap(), b"kept");
    assert_eq!(std::fs::read(path.join("sub/b")).unwrap(), b"moved");
}
#[tokio::test]
async fn hard_link_aliases_are_rejected_before_truncation_and_on_open_handles() {
    let (_temp, path, roots) = setup();
    let outside = tempfile::tempdir().unwrap();
    let original = path.join("file");
    std::fs::write(&original, b"keep this data").unwrap();
    let mut client = Client::new(roots).await;
    let handle = client.open("/p/file", 3).await;
    std::fs::hard_link(&original, outside.path().join("alias")).unwrap();
    assert_eq!(client.write(&handle, b"forbidden").await, 3);
    assert_eq!(status(&client.read(&handle).await), 3);
    let mut packet = fields(&[b"/p/file"]);
    packet.extend_from_slice(&18u32.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    assert_eq!(status(&client.call(3, packet).await), 3);
    assert_eq!(std::fs::read(&original).unwrap(), b"keep this data");
}
#[cfg(unix)]
#[tokio::test]
async fn symlinked_parent_cannot_escape_the_share() {
    let (_temp, path, roots) = setup();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), b"private").unwrap();
    std::os::unix::fs::symlink(outside.path(), path.join("escape")).unwrap();
    let mut client = Client::new(roots).await;
    let mut packet = fields(&[b"/p/escape/secret"]);
    packet.extend_from_slice(&1u32.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    let reply = client.call(3, packet).await;
    assert_eq!(reply[0], 101);
    assert_ne!(status(&reply), 0);
    assert_eq!(
        std::fs::read(outside.path().join("secret")).unwrap(),
        b"private"
    );
}
