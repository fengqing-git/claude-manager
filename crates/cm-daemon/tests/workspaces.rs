//! Each account's own folder on this computer (`folder.workspace`): made under the home folder
//! the first time, shared with that account alone, and the same folder every time after.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use cm_client::Client;
use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_proto::method;
use cm_proto::{
    AddFolder, ApiError, DeleteInstance, ErrorCode, Event, FolderState, FolderTarget, FolderView,
    InstancePatch, InstanceTarget, UpdateInstance,
};
use common::{
    TestDaemon, canonical, create_instance, fast_timing, next_event, project_dir, test_shortcuts,
};
use tempfile::TempDir;

/// A daemon whose user home is a temporary folder the folder rules accept.
async fn start() -> (TestDaemon, TempDir) {
    let home = tempfile::Builder::new()
        .prefix("home")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let user_home = home.path().to_owned();
    let daemon = TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home: user_home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
        guest_browser: cm_daemon::GuestBrowserChoice::Always,
    })
    .await;
    (daemon, home)
}

async fn workspace(client: &Client, account: &str) -> Result<FolderView, ApiError> {
    client
        .call::<method::FolderWorkspace>(InstanceTarget {
            instance: account.into(),
        })
        .await
}

async fn folders(client: &Client) -> Vec<FolderView> {
    client.call::<method::FolderList>(()).await.unwrap()
}

/// `<home>/Claude Manager`, spelled as the system resolves it.
fn parent(home: &TempDir) -> PathBuf {
    canonical(home.path()).join("Claude Manager")
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_first_call_makes_the_folder_and_shares_it_with_the_account_alone() {
    let (daemon, home) = start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    create_instance(&client, "Two", None).await;
    let mut events = client.subscribe(None).await.unwrap();

    let view = workspace(&client, "One").await.unwrap();
    let expected = parent(&home).join("One");
    assert_eq!(view.path, text(&expected));
    assert!(expected.is_dir());
    assert_eq!(view.instances, vec![one]);
    assert!(view.read_only.is_empty(), "the account may change it");
    assert_eq!(view.state, FolderState::Ok);
    assert_eq!(view.workspace_of, Some(one));
    next_event(
        &mut events,
        |event| matches!(event, Event::FolderChanged(changed) if changed.id == view.id && changed.workspace_of == Some(one)),
    )
    .await;
    assert_eq!(folders(&client).await, vec![view.clone()]);

    // The same folder again, and nothing changes: the next folder event is another folder's.
    assert_eq!(workspace(&client, "claude1").await.unwrap(), view);
    let project = project_dir();
    let other = client
        .call::<method::FolderAdd>(AddFolder {
            path: text(project.path()),
            instances: vec!["Two".into()],
            replace: false,
        })
        .await
        .unwrap();
    assert_eq!(other.workspace_of, None, "an ordinary shared folder");
    let event = next_event(&mut events, |event| {
        matches!(event, Event::FolderChanged(_) | Event::FolderRemoved(_))
    })
    .await;
    assert!(matches!(event, Event::FolderChanged(changed) if changed.id == other.id));
    assert_eq!(folders(&client).await.len(), 2);
    daemon.stop().await;
}

#[tokio::test]
async fn a_renamed_account_keeps_its_folder() {
    let (daemon, home) = start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    let first = workspace(&client, "One").await.unwrap();
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: one,
            patch: InstancePatch {
                name: Some("Renamed".into()),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let again = workspace(&client, "Renamed").await.unwrap();
    assert_eq!(again, first);
    assert_eq!(again.path, text(&parent(&home).join("One")));
    assert!(!parent(&home).join("Renamed").exists());
    daemon.stop().await;
}

#[tokio::test]
async fn a_deleted_folder_is_made_again_where_it_was() {
    let (daemon, _home) = start().await;
    let client = daemon.client().await;
    create_instance(&client, "One", None).await;
    let first = workspace(&client, "One").await.unwrap();
    std::fs::remove_dir(&first.path).unwrap();
    let missing = folders(&client).await;
    assert_eq!(missing[0].state, FolderState::Missing);

    let again = workspace(&client, "One").await.unwrap();
    assert_eq!(again.id, first.id, "the same shared folder");
    assert_eq!(again.path, first.path);
    assert_eq!(again.state, FolderState::Ok);
    assert!(Path::new(&first.path).is_dir());

    // Stopping sharing it doesn't make a second folder either.
    client
        .call::<method::FolderRemove>(FolderTarget { id: first.id })
        .await
        .unwrap();
    let shared_again = workspace(&client, "One").await.unwrap();
    assert_eq!(shared_again.path, first.path);
    assert_eq!(folders(&client).await.len(), 1);
    daemon.stop().await;
}

#[tokio::test]
async fn a_name_in_use_gets_a_number() {
    let (daemon, home) = start().await;
    let client = daemon.client().await;
    create_instance(&client, "Two", None).await;
    create_instance(&client, "A/B: C.", None).await;
    let existing = parent(&home).join("Two");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("notes.txt"), "the person's own").unwrap();

    let view = workspace(&client, "Two").await.unwrap();
    assert_eq!(view.path, text(&parent(&home).join("Two 2")));
    assert_eq!(
        std::fs::read_to_string(existing.join("notes.txt")).unwrap(),
        "the person's own"
    );
    let odd = workspace(&client, "A/B: C.").await.unwrap();
    assert_eq!(odd.path, text(&parent(&home).join("A_B_ C")));
    daemon.stop().await;
}

#[tokio::test]
async fn a_folder_inside_another_accounts_share_is_refused_and_nothing_changes() {
    let (daemon, home) = start().await;
    let client = daemon.client().await;
    create_instance(&client, "One", None).await;
    let two = create_instance(&client, "Two", None).await.instance.id;
    std::fs::create_dir_all(parent(&home)).unwrap();
    let around = client
        .call::<method::FolderAdd>(AddFolder {
            path: text(&parent(&home)),
            instances: vec!["Two".into()],
            replace: false,
        })
        .await
        .unwrap();

    let error = workspace(&client, "One").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::WorkspaceOverlapsShared);
    assert_eq!(
        error.param("path"),
        Some(text(&parent(&home).join("One")).as_str())
    );
    assert_eq!(error.param("folder"), Some(text(&parent(&home)).as_str()));
    assert_eq!(error.param("account"), Some("claude1"));
    assert!(!parent(&home).join("One").exists(), "nothing was made");
    let after = folders(&client).await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, around.id);
    assert_eq!(after[0].instances, vec![two], "nobody gained access");
    daemon.stop().await;
}

#[tokio::test]
async fn a_folder_around_another_accounts_share_is_refused() {
    let (daemon, _home) = start().await;
    let client = daemon.client().await;
    create_instance(&client, "One", None).await;
    let two = create_instance(&client, "Two", None).await.instance.id;
    let first = workspace(&client, "One").await.unwrap();
    client
        .call::<method::FolderRemove>(FolderTarget { id: first.id })
        .await
        .unwrap();
    let inside = Path::new(&first.path).join("sub");
    std::fs::create_dir(&inside).unwrap();
    client
        .call::<method::FolderAdd>(AddFolder {
            path: text(&inside),
            instances: vec!["Two".into()],
            replace: false,
        })
        .await
        .unwrap();

    let error = workspace(&client, "One").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::WorkspaceOverlapsShared);
    assert_eq!(error.param("folder"), Some(text(&inside).as_str()));
    let after = folders(&client).await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].instances, vec![two]);
    daemon.stop().await;
}

#[tokio::test]
async fn the_record_goes_with_the_account_and_the_files_stay() {
    let (daemon, home) = start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    let first = workspace(&client, "One").await.unwrap();
    std::fs::write(Path::new(&first.path).join("result.txt"), "kept").unwrap();
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: one,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let left = folders(&client).await;
    assert_eq!(left[0].id, first.id);
    assert_eq!(
        left[0].workspace_of, None,
        "no account's own folder any more"
    );
    assert!(Path::new(&first.path).join("result.txt").is_file());

    // A new account with the same name doesn't inherit the old one's files.
    let new = create_instance(&client, "One", None).await.instance.id;
    let view = workspace(&client, "One").await.unwrap();
    assert_eq!(view.path, text(&parent(&home).join("One 2")));
    assert_eq!(view.workspace_of, Some(new));
    daemon.stop().await;
}
