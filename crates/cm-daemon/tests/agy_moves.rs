//! An account with agy that came from a backup or from a copy, against in-process daemons: it is
//! one like any other, so somebody signs in to its agy here, and it can be taken out again.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use cm_model::{BackupPassword, Provider};
use cm_proto::{CreateAccountArchive, OpenAccountArchive, ProviderSetup, ProviderSignIn, method};
use common::agy::{AGY, KEY, Work, ZOE, account, agy, by_key, with_key};
use common::codex::{create_with, start, stop, view, window};
use common::{TestDaemon, backup, canonical};

fn password() -> BackupPassword {
    BackupPassword::from("portable account password".to_owned())
}

/// Somebody signs in to the agy of an account that just came, and then it goes.
async fn is_like_any_other(work: &Work) {
    work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!(work.agy().await.sign_in, by_key(None));
    work.ready().await.unwrap();
    assert_eq!(work.remove(true).await.unwrap(), None);
    let left = view(&work.window, work.id).await;
    assert!(!left.instance.has_antigravity && left.instance.has_claude);
    assert_eq!(agy(&work.window, work.id).await, None);
}

#[tokio::test]
async fn one_from_a_backup_can_be_used_and_taken_out() {
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("settings.cmbackup");
    let before = TestDaemon::start().await;
    let client = window(&before).await;
    let has = [Provider::Claude, AGY];
    let id = create_with(&client, "Work", &has).await;
    backup::create(&client, &path).await.unwrap();
    before.stop().await;

    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    backup::restore(&window, &path).await.unwrap();
    let work = Work { daemon, window, id };
    let new = work.agy().await;
    assert_eq!(new.setup, ProviderSetup::Waiting);
    assert_eq!(new.sign_in, ProviderSignIn::LeftBehind);
    is_like_any_other(&work).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn an_account_that_a_backup_gives_agy_has_it_at_once() {
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("settings.cmbackup");
    let work = Work::installed().await;
    backup::create(&work.window, &path).await.unwrap();
    work.remove(false).await.unwrap();
    assert_eq!(agy(&work.window, work.id).await, None);
    stop(&work.window, work.id).await;
    backup::restore(&work.window, &path).await.unwrap();
    assert_eq!(work.agy().await.setup, ProviderSetup::Waiting);
    start(&work.window, work.id).await;
    work.until(|agy| agy.setup == ProviderSetup::Ready).await;
    is_like_any_other(&work).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_from_a_copy_asks_for_the_sign_in_and_can_be_taken_out() {
    let files = tempfile::tempdir().unwrap();
    let path = canonical(files.path()).join("work.cmaccount");
    let to_path = |path: &Path| path.to_str().unwrap().to_owned();
    let given = Work::signed_in(ZOE).await;
    stop(&given.window, given.id).await;
    let asked = CreateAccountArchive {
        instance_id: given.id,
        path: to_path(&path),
        password: password(),
        overwrite: false,
        without_browser: false,
        without_codex_worktrees: false,
        without_antigravity_worktrees: false,
        with_antigravity_sign_in: false,
        operation: None,
    };
    let created = given.window.call::<method::AccountArchiveCreate>(asked);
    assert!(created.await.unwrap().summary.has_antigravity);
    assert_eq!(given.agy().await.sign_in, account(ZOE), "as before");
    given.daemon.stop().await;

    let daemon = TestDaemon::start().await;
    let window = window(&daemon).await;
    let open = OpenAccountArchive {
        path: to_path(&path),
        password: password(),
        operation: None,
    };
    let imported = window.call::<method::AccountArchiveImport>(open);
    let id = imported.await.unwrap().id;
    let work = Work { daemon, window, id };
    let new = work.agy().await;
    assert_eq!(new.sign_in, ProviderSignIn::LeftBehind);
    assert_eq!((new.setup, new.version), (ProviderSetup::Waiting, None));

    let work = work.restart().await;
    assert_eq!(work.agy().await.sign_in, ProviderSignIn::LeftBehind);

    // A look says no more than that nobody is signed in.
    start(&work.window, work.id).await;
    work.until(|agy| agy.setup == ProviderSetup::Ready).await;
    let looked = work.ask::<method::ProviderRefresh>().await.unwrap();
    assert_eq!(looked.sign_in, ProviderSignIn::LeftBehind);
    is_like_any_other(&work).await;
    work.daemon.stop().await;
}
