//! A task gives its account the folder it works in (`docs/crew.md`〈git〉): one the person did
//! not share with it is shared, able to change it, once; one it only read it may change from
//! then on, until the person decides again; another folder at the same place is refused. The
//! folder says which task did it.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_model::InstanceId;
use cm_proto::{AddFolder, FolderView, SetFolderReadOnly, method};
use common::{TestDaemon, create_instance, project_dir};
use serde_json::{Value, json};

struct Shared {
    daemon: TestDaemon,
    client: Client,
    project: tempfile::TempDir,
    folder: FolderView,
    owner: InstanceId,
    member: InstanceId,
}

/// A folder shared with Owner alone, and an account to work in it.
async fn shared() -> Shared {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let owner = create_instance(&client, "Owner", None).await.instance.id;
    let member = create_instance(&client, "Member", None).await.instance.id;
    let project = project_dir();
    let work = project.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let folder = client
        .call::<method::FolderAdd>(AddFolder {
            path: work.to_str().unwrap().into(),
            instances: vec!["Owner".into()],
            replace: false,
        })
        .await
        .unwrap();
    Shared {
        daemon,
        client,
        project,
        folder,
        owner,
        member,
    }
}

impl Shared {
    async fn give(&self, task: &str) -> Result<(), String> {
        let data = self.daemon.paths.data_dir();
        cm_daemon::testing::share_for_task(
            data,
            self.folder.id,
            self.member,
            self.owner,
            task,
            "Login page",
        )
        .await
        .unwrap()
    }

    async fn now(&self) -> FolderView {
        let folders = self.client.call::<method::FolderList>(()).await.unwrap();
        folders
            .into_iter()
            .find(|folder| folder.id == self.folder.id)
            .unwrap()
    }

    async fn marks(&self) -> Value {
        serde_json::to_value(self.now().await.shared_for_tasks).unwrap()
    }
}

#[tokio::test]
async fn an_account_without_the_folder_gets_it_once_able_to_change_it() {
    let shared = shared().await;
    shared.give("t7k2a").await.unwrap();
    let folder = shared.now().await;
    assert!(folder.instances.contains(&shared.member));
    assert!(!folder.read_only.contains(&shared.member));
    let marks = shared.marks().await;
    assert_eq!(
        marks,
        json!([{
            "instance": shared.member,
            "change": "shared",
            "leader": shared.owner,
            "job": "t7k2a",
            "label": "Login page",
            "at": marks[0]["at"],
        }]),
        "the folder says which task shared it"
    );
    // The next task finds it shared and changes nothing.
    shared.give("t8m3b").await.unwrap();
    assert_eq!(shared.marks().await, marks);
    shared.daemon.stop().await;
}

#[tokio::test]
async fn an_account_that_only_reads_the_folder_may_change_it_until_the_person_decides_again() {
    let shared = shared().await;
    shared.give("t7k2a").await.unwrap();
    let read_only = || {
        shared
            .client
            .call::<method::FolderSetReadOnly>(SetFolderReadOnly {
                id: shared.folder.id,
                instance: shared.member,
                read_only: true,
            })
    };
    read_only().await.unwrap();
    shared.give("t8m3b").await.unwrap();
    assert!(!shared.now().await.read_only.contains(&shared.member));
    let marks = shared.marks().await;
    assert_eq!(marks[0]["change"], "madeWritable");
    assert_eq!(marks[0]["job"], "t8m3b");
    read_only().await.unwrap();
    assert!(shared.now().await.read_only.contains(&shared.member));
    assert_eq!(shared.marks().await, json!([]));
    shared.daemon.stop().await;
}

#[tokio::test]
async fn another_folder_at_the_same_place_is_refused() {
    let shared = shared().await;
    let work = shared.project.path().join("work");
    std::fs::rename(&work, shared.project.path().join("moved")).unwrap();
    std::fs::create_dir(&work).unwrap();
    let refused = shared.give("t7k2a").await.unwrap_err();
    assert!(
        refused.starts_with("another folder now sits at"),
        "{refused}"
    );
    assert!(!shared.now().await.instances.contains(&shared.member));
    shared.daemon.stop().await;
}
