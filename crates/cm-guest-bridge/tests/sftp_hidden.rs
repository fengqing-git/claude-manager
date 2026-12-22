#![allow(clippy::unwrap_used)]
#![cfg(feature = "host")]
mod common;
use cm_guest_bridge::sftp::{SharedDirectory, SharedRoots};
use common::Client;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const NOT_FOUND: u32 = 2;
const DENIED: u32 = 3;
const COMPOSED: &str = "caf\u{e9}";
const DECOMPOSED: &str = "cafe\u{301}";

fn base() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    (temp, base)
}
fn shared(path: &Path) -> Vec<SharedDirectory> {
    vec![SharedDirectory {
        key: "p".into(),
        path: path.to_owned(),
        read_only: false,
        conversations: None,
    }]
}
fn hiding(root: &Path, hidden: &[&str]) -> Arc<SharedRoots> {
    let hidden = hidden.iter().map(|path| root.join(path)).collect();
    let roots = Arc::new(SharedRoots::with_hidden(hidden));
    roots.replace(shared(root)).unwrap();
    roots
}
fn names(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn hidden_folder_and_everything_inside_read_as_missing() {
    let (_temp, root) = base();
    fs::create_dir_all(root.join("data/app/logs")).unwrap();
    fs::write(root.join("data/app/secret"), b"private").unwrap();
    fs::create_dir(root.join("data/other")).unwrap();
    let mut client = Client::new(hiding(&root, &["data/app"])).await;
    for path in ["/p/data/app", "/p/data/app/secret", "/p/data/app/logs"] {
        for kind in [7, 16, 17, 19] {
            assert_eq!(client.on_path(kind, path).await, NOT_FOUND, "{kind} {path}");
        }
        assert_eq!(client.list(path).await, Err(NOT_FOUND), "{path}");
        assert_eq!(client.try_open(path, 1).await, NOT_FOUND, "{path}");
    }
    assert_eq!(client.list("/p/data").await, Ok(vec!["other".into()]));
    assert_eq!(client.list("/p").await, Ok(vec!["data".into()]));
    assert_eq!(client.on_path(17, "/p/data").await, 0);
    assert_eq!(client.on_path(17, "/p/data/other").await, 0);
}

#[tokio::test]
async fn hidden_folder_cannot_be_changed_from_the_guest() {
    let (_temp, root) = base();
    fs::create_dir_all(root.join("data/app")).unwrap();
    fs::write(root.join("data/app/secret"), b"private").unwrap();
    fs::create_dir(root.join("spare")).unwrap();
    fs::write(root.join("file"), b"plain").unwrap();
    let mut client = Client::new(hiding(&root, &["data/app"])).await;
    assert_eq!(client.mkdir("/p/data/app").await, DENIED);
    assert_eq!(client.try_open("/p/data/app", 2 | 8).await, DENIED);
    assert_eq!(client.setstat("/p/data/app").await, DENIED);
    assert_eq!(client.symlink("/p/data/app", "spare").await, DENIED);
    assert_eq!(client.rename("/p/spare", "/p/data/app").await, DENIED);
    assert_eq!(client.posix_rename("/p/spare", "/p/data/app").await, DENIED);
    assert_eq!(client.rename("/p/data/app", "/p/stolen").await, DENIED);
    assert_eq!(client.on_path(13, "/p/data/app").await, DENIED);
    assert_eq!(client.on_path(15, "/p/data/app").await, DENIED);
    assert_eq!(client.mkdir("/p/data/app/new").await, NOT_FOUND);
    assert_eq!(client.try_open("/p/data/app/secret", 2).await, NOT_FOUND);
    assert_eq!(
        client.try_open("/p/data/app/planted", 2 | 8).await,
        NOT_FOUND
    );
    assert_eq!(client.setstat("/p/data/app/secret").await, NOT_FOUND);
    assert_eq!(client.on_path(13, "/p/data/app/secret").await, NOT_FOUND);
    assert_eq!(
        client.rename("/p/data/app/secret", "/p/stolen").await,
        NOT_FOUND
    );
    assert_eq!(
        client.rename("/p/file", "/p/data/app/planted").await,
        NOT_FOUND
    );
    assert_eq!(names(&root.join("data/app")), ["secret"]);
    assert_eq!(fs::read(root.join("data/app/secret")).unwrap(), b"private");
    assert_eq!(names(&root), ["data", "file", "spare"]);
}

#[tokio::test]
async fn folders_on_the_way_to_a_hidden_folder_stay_in_place() {
    let (_temp, root) = base();
    fs::create_dir_all(root.join("staging/bin")).unwrap();
    fs::write(root.join("staging/bin/claude1"), b"planted").unwrap();
    let mut client = Client::new(hiding(&root, &[".local/bin"])).await;
    assert_eq!(client.rename("/p/staging", "/p/.local").await, DENIED);
    assert_eq!(client.posix_rename("/p/staging", "/p/.local").await, DENIED);
    assert_eq!(client.symlink("/p/.local", "staging").await, DENIED);
    assert_eq!(client.try_open("/p/.local", 2 | 8).await, DENIED);
    assert_eq!(client.mkdir("/p/.local").await, 0);
    assert_eq!(client.mkdir("/p/.local/bin").await, DENIED);
    assert_eq!(
        client.rename("/p/staging/bin", "/p/.local/bin").await,
        DENIED
    );
    assert_eq!(client.rename("/p/.local", "/p/moved").await, DENIED);
    assert_eq!(client.on_path(15, "/p/.local").await, DENIED);
    assert_eq!(client.list("/p/.local").await, Ok(Vec::new()));
    assert!(names(&root.join(".local")).is_empty());
    assert_eq!(names(&root.join("staging/bin")), ["claude1"]);
}

#[tokio::test]
async fn other_letter_cases_of_a_hidden_folder_are_hidden() {
    let (_temp, root) = base();
    fs::create_dir_all(root.join("data/app")).unwrap();
    fs::create_dir(root.join(".local")).unwrap();
    let is_case_insensitive = root.join(".LOCAL").is_dir();
    let mut client = Client::new(hiding(&root, &["data/app", ".local/bin"])).await;
    assert_eq!(client.on_path(17, "/p/data/APP").await, NOT_FOUND);
    assert_eq!(client.on_path(17, "/p/DATA/App").await, NOT_FOUND);
    assert_eq!(client.list("/p/Data/aPp").await, Err(NOT_FOUND));
    assert_eq!(client.mkdir("/p/.local/BIN").await, DENIED);
    let expected = if is_case_insensitive {
        DENIED
    } else {
        NOT_FOUND
    };
    assert_eq!(client.mkdir("/p/.LOCAL/Bin").await, expected);
    assert!(names(&root.join(".local")).is_empty());
}

#[tokio::test]
async fn hidden_folder_made_after_sharing_is_hidden_by_its_path() {
    let (_temp, root) = base();
    let mut client = Client::new(hiding(&root, &[".local/bin"])).await;
    fs::create_dir_all(root.join(".local/bin")).unwrap();
    fs::write(root.join(".local/bin/claude1"), b"#!/bin/sh\n").unwrap();
    assert_eq!(client.on_path(17, "/p/.local/bin").await, NOT_FOUND);
    assert_eq!(client.on_path(17, "/p/.local/bin/claude1").await, NOT_FOUND);
    assert_eq!(client.try_open("/p/.local/bin/claude1", 2).await, NOT_FOUND);
    assert_eq!(client.list("/p/.local").await, Ok(Vec::new()));
    assert_eq!(client.list("/p").await, Ok(vec![".local".into()]));
}

#[tokio::test]
async fn hidden_folder_renamed_by_the_host_stays_hidden() {
    let (_temp, root) = base();
    fs::create_dir_all(root.join("data/app")).unwrap();
    fs::write(root.join("data/app/secret"), b"private").unwrap();
    let roots = hiding(&root, &["data/app"]);
    let mut client = Client::new(roots.clone()).await;
    fs::rename(root.join("data/app"), root.join("data/renamed")).unwrap();
    assert_eq!(client.on_path(17, "/p/data/renamed").await, NOT_FOUND);
    roots.replace(shared(&root)).unwrap();
    for path in ["/p/data/renamed", "/p/data/renamed/secret"] {
        assert_eq!(client.on_path(17, path).await, NOT_FOUND, "{path}");
        assert_eq!(client.try_open(path, 1).await, NOT_FOUND, "{path}");
    }
    assert_eq!(client.list("/p/data").await, Ok(Vec::new()));
    assert_eq!(
        client.rename("/p/data/renamed", "/p/data/taken").await,
        DENIED
    );
    assert_eq!(names(&root.join("data")), ["renamed"]);
}

#[tokio::test]
async fn another_spelling_of_the_way_to_a_hidden_folder_is_followed() {
    let (_temp, root) = base();
    let mut client = Client::new(hiding(&root, &[&format!("{COMPOSED}/bin")])).await;
    fs::create_dir(root.join(COMPOSED)).unwrap();
    // Only a filesystem that treats both Unicode spellings as one name (APFS) has the alias.
    if !root.join(DECOMPOSED).is_dir() {
        return;
    }
    let alias = format!("/p/{DECOMPOSED}");
    assert_eq!(client.mkdir(&format!("{alias}/bin")).await, DENIED);
    assert!(names(&root.join(COMPOSED)).is_empty());
    fs::create_dir(root.join(COMPOSED).join("bin")).unwrap();
    assert_eq!(client.on_path(17, &format!("{alias}/bin")).await, NOT_FOUND);
    assert_eq!(client.list(&alias).await, Ok(Vec::new()));
    assert_eq!(client.rename(&alias, "/p/moved").await, DENIED);
}

#[tokio::test]
async fn share_named_by_another_spelling_still_hides() {
    let (_temp, base) = base();
    let real = base.join(COMPOSED);
    fs::create_dir_all(real.join("data/app")).unwrap();
    let alias = base.join(DECOMPOSED);
    if !alias.is_dir() {
        return;
    }
    let roots = Arc::new(SharedRoots::with_hidden(vec![real.join("data/app")]));
    roots.replace(shared(&alias)).unwrap();
    let mut client = Client::new(roots).await;
    assert_eq!(client.on_path(17, "/p/data/app").await, NOT_FOUND);
    assert_eq!(client.list("/p/data").await, Ok(Vec::new()));
}

#[tokio::test]
async fn share_inside_a_hidden_folder_is_served_as_usual() {
    let (_temp, base) = base();
    let app = base.join("app");
    let root = app.join("accounts/one");
    fs::create_dir_all(&root).unwrap();
    let roots = Arc::new(SharedRoots::with_hidden(vec![
        app.clone(),
        base.join("home/.local/bin"),
    ]));
    let mut shares = shared(&root);
    shares.push(SharedDirectory {
        key: "q".into(),
        path: app.clone(),
        read_only: false,
        conversations: None,
    });
    roots.replace(shares).unwrap();
    let mut client = Client::new(roots).await;
    let handle = client.open("/p/file", 1 | 2 | 8 | 32).await;
    assert_eq!(client.write(&handle, b"kept").await, 0);
    assert_eq!(client.mkdir("/p/sub").await, 0);
    assert_eq!(client.rename("/p/file", "/p/sub/file").await, 0);
    assert_eq!(client.list("/p").await, Ok(vec!["sub".into()]));
    assert_eq!(client.list("/p/sub").await, Ok(vec!["file".into()]));
    assert_eq!(client.on_path(17, "/p/sub/file").await, 0);
    assert_eq!(fs::read(root.join("sub/file")).unwrap(), b"kept");
    assert_eq!(client.list("/q").await, Ok(vec!["accounts".into()]));
    assert_eq!(client.list("/q/accounts/one").await, Ok(vec!["sub".into()]));
}

#[tokio::test]
async fn disk_location_is_hidden_by_its_name_in_any_share() {
    let (_temp, root) = base();
    let account = root.join("Claude Manager Linux/account");
    fs::create_dir_all(&account).unwrap();
    fs::write(account.join("disk.img"), b"private").unwrap();
    fs::create_dir_all(root.join("sub/Claude Manager Linux (dev)")).unwrap();
    fs::create_dir(root.join("notes~")).unwrap();
    fs::write(root.join("notes~/file"), b"plain").unwrap();
    // Nobody told this service of any folder to hide.
    let roots = Arc::new(SharedRoots::default());
    roots.replace(shared(&root)).unwrap();
    let mut client = Client::new(roots).await;
    for path in [
        "/p/Claude Manager Linux",
        "/p/claude manager LINUX",
        "/p/Claude Manager Linux/account",
        "/p/Claude Manager Linux/account/disk.img",
        "/p/sub/Claude Manager Linux (dev)",
    ] {
        for kind in [7, 16, 17, 19] {
            assert_eq!(client.on_path(kind, path).await, NOT_FOUND, "{kind} {path}");
        }
        assert_eq!(client.list(path).await, Err(NOT_FOUND), "{path}");
        assert_eq!(client.try_open(path, 1).await, NOT_FOUND, "{path}");
    }
    for path in [
        "/p/Claude Manager Linux",
        "/p/sub/CLAUDE MANAGER LINUX (DEV)",
        "/p/sub/Claude Manager Linux",
    ] {
        assert_eq!(client.mkdir(path).await, DENIED, "{path}");
        assert_eq!(client.try_open(path, 2 | 8).await, DENIED, "{path}");
        assert_eq!(client.symlink(path, "sub").await, DENIED, "{path}");
        assert_eq!(client.on_path(15, path).await, DENIED, "{path}");
        assert_eq!(client.rename(path, "/p/stolen").await, DENIED, "{path}");
        assert_eq!(client.rename("/p/notes~", path).await, DENIED, "{path}");
    }
    assert_eq!(
        client.list("/p").await,
        Ok(vec!["notes~".into(), "sub".into()])
    );
    assert_eq!(client.list("/p/sub").await, Ok(Vec::new()));
    assert_eq!(client.list("/p/notes~").await, Ok(vec!["file".into()]));
    assert_eq!(client.mkdir("/p/sub/Claude Manager").await, 0);
    assert_eq!(fs::read(account.join("disk.img")).unwrap(), b"private");
}

#[tokio::test]
async fn short_name_of_a_disk_location_is_hidden() {
    let (_temp, root) = base();
    fs::create_dir_all(root.join("Claude Manager Linux/account")).unwrap();
    // Only some Windows volumes give folders a short name.
    if !root.join("CLAUDE~1").is_dir() {
        return;
    }
    let roots = Arc::new(SharedRoots::default());
    roots.replace(shared(&root)).unwrap();
    let mut client = Client::new(roots).await;
    for path in ["/p/CLAUDE~1", "/p/claude~1/account"] {
        assert_eq!(client.on_path(17, path).await, NOT_FOUND, "{path}");
        assert_eq!(client.list(path).await, Err(NOT_FOUND), "{path}");
    }
    assert_eq!(client.mkdir("/p/CLAUDE~1").await, DENIED);
    assert_eq!(client.on_path(15, "/p/CLAUDE~1").await, DENIED);
    assert_eq!(client.rename("/p/CLAUDE~1", "/p/stolen").await, DENIED);
}

#[tokio::test]
async fn share_of_a_disk_location_shows_nothing() {
    let (_temp, base) = base();
    let location = base.join("Claude Manager Linux");
    let account = location.join("account");
    fs::create_dir_all(account.join("logs")).unwrap();
    fs::write(account.join("disk.img"), b"private").unwrap();
    fs::write(location.join("location.json"), b"{}").unwrap();
    for root in [&location, &account] {
        let roots = Arc::new(SharedRoots::default());
        roots.replace(shared(root)).unwrap();
        let mut client = Client::new(roots).await;
        assert_eq!(client.on_path(17, "/p").await, 0);
        assert_eq!(client.list("/p").await, Ok(Vec::new()));
        for path in [
            "/p/location.json",
            "/p/account",
            "/p/account/disk.img",
            "/p/disk.img",
            "/p/logs",
        ] {
            assert_eq!(client.on_path(17, path).await, NOT_FOUND, "{path}");
            assert_eq!(client.list(path).await, Err(NOT_FOUND), "{path}");
            assert_eq!(client.try_open(path, 1).await, NOT_FOUND, "{path}");
        }
        assert_eq!(client.mkdir("/p/new").await, DENIED);
        assert_eq!(client.try_open("/p/new", 2 | 8).await, DENIED);
        assert_eq!(client.on_path(13, "/p/disk.img").await, DENIED);
        assert_eq!(client.on_path(13, "/p/location.json").await, DENIED);
        assert_eq!(client.rename("/p/account", "/p/moved").await, DENIED);
        assert_eq!(client.rename("/p/logs", "/p/moved").await, DENIED);
        assert_eq!(client.mkdir("/p/account/new").await, NOT_FOUND);
    }
    assert_eq!(names(&location), ["account", "location.json"]);
    assert_eq!(names(&account), ["disk.img", "logs"]);
}

#[tokio::test]
async fn share_without_hidden_folders_is_served_as_before() {
    let (_temp, base) = base();
    let root = base.join("project");
    fs::create_dir_all(root.join("app")).unwrap();
    fs::create_dir_all(root.join(".local/bin")).unwrap();
    let roots = Arc::new(SharedRoots::with_hidden(vec![
        base.join("app"),
        base.join("home/.local/bin"),
    ]));
    roots.replace(shared(&root)).unwrap();
    let mut client = Client::new(roots).await;
    assert_eq!(
        client.list("/p").await,
        Ok(vec![".local".into(), "app".into()])
    );
    assert_eq!(client.list("/p/.local").await, Ok(vec!["bin".into()]));
    assert_eq!(client.on_path(17, "/p/app").await, 0);
    assert_eq!(client.mkdir("/p/app/sub").await, 0);
    assert_eq!(client.rename("/p/.local/bin", "/p/.local/moved").await, 0);
    assert_eq!(client.on_path(15, "/p/.local/moved").await, 0);
    assert_eq!(client.on_path(15, "/p/.local").await, 0);
    let linked = client.symlink("/p/link", "app").await;
    // Windows lets only some accounts make links.
    if cfg!(windows) && linked != 0 {
        assert_eq!(names(&root), ["app"]);
        return;
    }
    assert_eq!(linked, 0);
    assert_eq!(names(&root), ["app", "link"]);
}

#[cfg(unix)]
#[tokio::test]
async fn listing_leaves_out_entries_it_cannot_read() {
    use std::os::unix::fs::PermissionsExt;
    let (_temp, root) = base();
    fs::create_dir_all(root.join("data/app")).unwrap();
    fs::write(root.join("readable"), b"shown").unwrap();
    fs::write(root.join("locked"), b"unreadable").unwrap();
    fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
    // Root opens any file, so there is nothing unreadable to leave out.
    if fs::File::open(root.join("locked")).is_ok() {
        return;
    }
    let plain = Arc::new(SharedRoots::default());
    plain.replace(shared(&root)).unwrap();
    let mut client = Client::new(plain).await;
    assert_eq!(
        client.list("/p").await,
        Ok(vec!["data".into(), "readable".into()])
    );
    let mut client = Client::new(hiding(&root, &["data/app"])).await;
    assert_eq!(
        client.list("/p").await,
        Ok(vec!["data".into(), "readable".into()])
    );
}
