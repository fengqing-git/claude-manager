//! Shared folders never overlap: a folder inside a shared one is covered by it, and a folder
//! around shared ones replaces them only when asked to.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use cm_client::Client;
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{
    AddFolder, ApiError, CheckFolder, DeleteInstance, ErrorCode, Event, FolderView,
    SetFolderAccess, SetFolderReadOnly,
};
use common::{TestDaemon, canonical, create_instance, next_event, project_dir};

async fn add(
    client: &Client,
    path: &Path,
    accounts: &[&str],
    replace: bool,
) -> Result<FolderView, ApiError> {
    client
        .call::<method::FolderAdd>(AddFolder {
            path: path.to_str().unwrap().into(),
            instances: accounts
                .iter()
                .map(|account| (*account).to_owned())
                .collect(),
            replace,
        })
        .await
}

fn path_of(path: &Path) -> String {
    canonical(path).to_str().unwrap().to_owned()
}

fn sorted(mut ids: Vec<InstanceId>) -> Vec<InstanceId> {
    ids.sort();
    ids
}

#[tokio::test]
async fn folders_inside_a_shared_folder_are_covered_by_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    let two = create_instance(&client, "Two", None).await.instance.id;
    let project = project_dir();
    let work = project.path().join("work");
    let app = work.join("app");
    std::fs::create_dir_all(&app).unwrap();

    let shared = add(&client, &work, &["One"], false).await.unwrap();
    let covered = add(&client, &app, &["One"], false).await.unwrap();
    assert_eq!(
        covered.id, shared.id,
        "no new share for a folder inside one"
    );
    assert_eq!(covered.path, path_of(&work));
    assert_eq!(
        client.call::<method::FolderList>(()).await.unwrap().len(),
        1
    );

    let error = add(&client, &app, &["One", "Two"], false)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::FolderInsideShared);
    assert_eq!(error.param("folder"), Some(path_of(&work).as_str()));
    assert_eq!(error.param("path"), Some(path_of(&app).as_str()));
    assert_eq!(error.param("accounts"), Some("claude2"));
    let folders = client.call::<method::FolderList>(()).await.unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].instances, vec![one], "nothing changed");

    // Agreeing means sharing the covering folder itself.
    let widened = add(&client, &work, &["Two"], false).await.unwrap();
    assert_eq!(widened.instances, sorted(vec![one, two]));
    let check = client
        .call::<method::FolderCheck>(CheckFolder {
            path: app.to_str().unwrap().into(),
            instance: "Two".into(),
        })
        .await
        .unwrap();
    assert!(check.is_shared);
    daemon.stop().await;
}

#[tokio::test]
async fn a_folder_around_shared_ones_replaces_them_only_when_asked() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    let two = create_instance(&client, "Two", None).await.instance.id;
    let three = create_instance(&client, "Three", None).await.instance.id;
    let project = project_dir();
    let site = project.path().join("site");
    let (blog, shop) = (site.join("blog"), site.join("shop"));
    std::fs::create_dir_all(&blog).unwrap();
    std::fs::create_dir_all(&shop).unwrap();
    let blog_view = add(&client, &blog, &["One"], false).await.unwrap();
    let shop_view = add(&client, &shop, &["Two"], false).await.unwrap();

    let error = add(&client, &site, &["Three"], false).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::FolderContainsShared);
    assert_eq!(error.param("count"), Some("2"));
    let folders = error.param("folders").unwrap();
    assert!(folders.contains(&path_of(&blog)) && folders.contains(&path_of(&shop)));
    assert_eq!(
        client.call::<method::FolderList>(()).await.unwrap().len(),
        2
    );

    let mut events = client.subscribe(None).await.unwrap();
    let replaced = add(&client, &site, &["Three"], true).await.unwrap();
    assert_eq!(replaced.path, path_of(&site));
    assert_eq!(replaced.instances, sorted(vec![one, two, three]));
    let folders = client.call::<method::FolderList>(()).await.unwrap();
    assert_eq!(folders.len(), 1, "the replaced folders are gone");
    for id in [blog_view.id, shop_view.id] {
        next_event(
            &mut events,
            |event| matches!(event, Event::FolderRemoved(removed) if removed.id == id),
        )
        .await;
    }
    daemon.stop().await;
}

#[tokio::test]
async fn sessions_suggest_the_covering_folder() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "One", None).await;
    create_instance(&client, "Two", None).await;
    let project = project_dir();
    let work = project.path().join("work");
    let deep = work.join("app/src");
    std::fs::create_dir_all(&deep).unwrap();
    add(&client, &work, &["One"], false).await.unwrap();

    let check = client
        .call::<method::FolderCheck>(CheckFolder {
            path: deep.to_str().unwrap().into(),
            instance: "Two".into(),
        })
        .await
        .unwrap();
    assert!(!check.is_shared);
    assert_eq!(check.suggestion, Some(path_of(&work)));
    daemon.stop().await;
}

#[tokio::test]
async fn suggestions_avoid_replacing_shared_folders() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "One", None).await;
    create_instance(&client, "Two", None).await;
    let project = project_dir();
    let repo = project.path().join("repo");
    let (docs, tools) = (repo.join("docs"), repo.join("tools"));
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir_all(&tools).unwrap();
    add(&client, &docs, &["One"], false).await.unwrap();

    // The repository would swallow docs, so the folder itself is offered instead.
    let check = client
        .call::<method::FolderCheck>(CheckFolder {
            path: tools.to_str().unwrap().into(),
            instance: "Two".into(),
        })
        .await
        .unwrap();
    assert_eq!(check.suggestion, Some(path_of(&tools)));
    daemon.stop().await;
}

async fn set_read_only(
    client: &Client,
    folder: &FolderView,
    instance: InstanceId,
    read_only: bool,
) -> Result<FolderView, ApiError> {
    client
        .call::<method::FolderSetReadOnly>(SetFolderReadOnly {
            id: folder.id,
            instance,
            read_only,
        })
        .await
}

#[tokio::test]
async fn every_account_writes_a_shared_folder_unless_it_only_reads_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    let two = create_instance(&client, "Two", None).await.instance.id;
    let three = create_instance(&client, "Three", None).await.instance.id;
    let project = project_dir();

    let folder = add(&client, project.path(), &["Two", "One"], false)
        .await
        .unwrap();
    assert_eq!(folder.instances, sorted(vec![one, two]));
    assert!(folder.read_only.is_empty(), "every account named may write");

    let mut events = client.subscribe(None).await.unwrap();
    let reading = set_read_only(&client, &folder, two, true).await.unwrap();
    assert_eq!(reading.read_only, vec![two]);
    next_event(
        &mut events,
        |event| matches!(event, Event::FolderChanged(view) if view.read_only == vec![two]),
    )
    .await;
    // Sharing again adds writers and keeps what the others may do.
    let folder = add(&client, project.path(), &["Three", "Two"], false)
        .await
        .unwrap();
    assert_eq!(folder.instances, sorted(vec![one, two, three]));
    assert_eq!(folder.read_only, vec![two]);

    let stranger = create_instance(&client, "Four", None).await;
    let refused = set_read_only(&client, &folder, stranger.instance.id, false)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::FolderNotShared);
    assert_eq!(refused.param("account"), Some("claude4"));
    assert_eq!(
        refused.param("path"),
        Some(path_of(project.path()).as_str())
    );
    let missing = set_read_only(&client, &folder, InstanceId::generate(), true)
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);

    // Accounts that keep their access keep what they may do; new ones may write.
    let narrowed = client
        .call::<method::FolderSetAccess>(SetFolderAccess {
            id: folder.id,
            instances: vec![one, two],
        })
        .await
        .unwrap();
    assert_eq!(narrowed.read_only, vec![two]);
    let widened = client
        .call::<method::FolderSetAccess>(SetFolderAccess {
            id: folder.id,
            instances: vec![one, two, three],
        })
        .await
        .unwrap();
    assert_eq!(widened.read_only, vec![two]);
    let writing = set_read_only(&client, &folder, two, false).await.unwrap();
    assert!(writing.read_only.is_empty());

    // Deleting an account takes it off the folder.
    set_read_only(&client, &folder, one, true).await.unwrap();
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: one,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let folders = client.call::<method::FolderList>(()).await.unwrap();
    assert_eq!(folders[0].instances, sorted(vec![two, three]));
    assert!(folders[0].read_only.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn a_folder_around_shared_ones_keeps_their_readers_reading() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    let two = create_instance(&client, "Two", None).await.instance.id;
    let outer_project = project_dir();
    let outer = outer_project.path().join("outer");
    let nested = outer.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    let inner = add(&client, &nested, &["One"], false).await.unwrap();
    set_read_only(&client, &inner, one, true).await.unwrap();
    let replaced = add(&client, &outer, &["Two"], true).await.unwrap();
    assert_eq!(replaced.instances, sorted(vec![one, two]));
    assert_eq!(replaced.read_only, vec![one]);
    daemon.stop().await;
}
