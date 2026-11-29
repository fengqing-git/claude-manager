//! Collaboration shares the repository by itself (`docs/delegation.md`〈自動共用資料夾〉): a
//! task for an account the user did not share the folder with shares it, able to change it,
//! before the account starts, once, and keeps it; an account that only read it may change it
//! from then on; a folder that cannot be shared says why before the account starts, and the
//! account never starts. The folder says which task did it.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_sharing` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::path::Path;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::TeamJobState;
use serde_json::{Value, json};
use work_orders_support::{Factory, Setup, rpc, session, task};

/// How long a task for an account that may take it has to start.
const STARTS_WITHIN: Duration = Duration::from_secs(30);

fn not_shared() -> Setup {
    Setup {
        shared_with_helpers: false,
        ..Setup::default()
    }
}

/// The repository as `folder.list` shows it.
async fn repository(factory: &Factory) -> Value {
    let folders = rpc(&factory.client, "folder.list", Value::Null)
        .await
        .unwrap();
    folders
        .as_array()
        .unwrap()
        .iter()
        .find(|folder| Path::new(folder["path"].as_str().unwrap()) == factory.repo)
        .cloned()
        .expect("the repository is shared")
}

fn has(list: &Value, account: InstanceId) -> bool {
    list.as_array()
        .is_some_and(|ids| ids.iter().any(|id| id == account.to_string().as_str()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_for_an_account_without_the_folder_shares_it_once_and_starts() {
    let mut factory = Factory::start(not_shared()).await;
    let before = repository(&factory).await;
    assert!(!has(&before["instances"], factory.alpha), "{before:#}");

    let first = factory
        .create(json!([task(
            "one",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    assert!(
        factory
            .workers
            .starts_within(&first.id, STARTS_WITHIN)
            .await,
        "Alpha starts although the user never shared the folder with it: {:#?}",
        factory.job(&first.id).await
    );
    let mut run = factory.workers.take_job(&first.id).await;
    assert!(run.cwd.starts_with(&factory.repo), "{}", run.cwd.display());

    let shared = repository(&factory).await;
    assert!(has(&shared["instances"], factory.alpha), "{shared:#}");
    assert!(
        !has(&shared["readOnly"], factory.alpha),
        "Alpha may change it: {shared:#}"
    );
    assert!(
        !has(&shared["instances"], factory.beta),
        "only who works: {shared:#}"
    );
    // Named by its title: people never see a task's number.
    let first_label = factory.job(&first.id).await.title;
    assert_eq!(
        shared["sharedForTasks"],
        json!([{
            "instance": factory.alpha,
            "change": "shared",
            "leader": factory.main,
            "job": first.id,
            "label": first_label,
            "at": shared["sharedForTasks"][0]["at"],
        }]),
        "the folder says which task shared it: {shared:#}"
    );
    assert!(shared["sharedForTasks"][0]["at"].is_string(), "{shared:#}");
    run.start(&session());
    run.report("", "## Done\nDone.");
    factory.until_state(&first.id, TeamJobState::Review).await;

    // The next task for Alpha finds the folder shared and changes nothing.
    let second = factory
        .create(json!([task(
            "two",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    let mut run = factory.workers.take_job(&second.id).await;
    let again = repository(&factory).await;
    assert_eq!(
        again["sharedForTasks"], shared["sharedForTasks"],
        "{again:#}"
    );
    assert_eq!(again["instances"], shared["instances"], "{again:#}");
    run.start(&session());
    run.report("", "## Done\nDone.");
    factory.until_state(&second.id, TeamJobState::Review).await;
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_for_an_account_that_only_reads_the_folder_lets_it_change_it() {
    let mut factory = Factory::start(Setup::default()).await;
    let folder = repository(&factory).await;
    rpc(
        &factory.client,
        "folder.setReadOnly",
        json!({"id": folder["id"], "instance": factory.alpha, "readOnly": true}),
    )
    .await
    .unwrap();
    let job = factory
        .create(json!([task(
            "fix",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    assert!(
        factory.workers.starts_within(&job.id, STARTS_WITHIN).await,
        "Alpha starts: {:#?}",
        factory.job(&job.id).await
    );
    let mut run = factory.workers.take_job(&job.id).await;
    let changed = repository(&factory).await;
    assert!(!has(&changed["readOnly"], factory.alpha), "{changed:#}");
    let marks = changed["sharedForTasks"].as_array().unwrap();
    assert_eq!(marks.len(), 1, "{changed:#}");
    assert_eq!(marks[0]["instance"], json!(factory.alpha));
    assert_eq!(marks[0]["change"], "madeWritable");
    assert_eq!(marks[0]["job"], job.id.as_str());
    assert_eq!(marks[0]["label"], factory.job(&job.id).await.title.as_str());
    run.start(&session());
    run.report("", "## Done\nDone.");
    factory.until_state(&job.id, TeamJobState::Review).await;

    // The user decides again: read-only, and the mark is gone.
    rpc(
        &factory.client,
        "folder.setReadOnly",
        json!({"id": folder["id"], "instance": factory.alpha, "readOnly": true}),
    )
    .await
    .unwrap();
    let decided = repository(&factory).await;
    assert!(has(&decided["readOnly"], factory.alpha), "{decided:#}");
    assert!(decided.get("sharedForTasks").is_none(), "{decided:#}");
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_cannot_be_shared_says_why_before_the_account_starts() {
    let factory = Factory::start(Setup {
        factory_running: false,
        ..not_shared()
    })
    .await;
    let queued = factory
        .create(json!([task(
            "blocked",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    // Another folder now sits where the repository was shared.
    let moved = factory.repo.with_extension("moved");
    std::fs::rename(&factory.repo, &moved).unwrap();
    std::fs::create_dir(&factory.repo).unwrap();
    // Its own repository, so a regression that lets Alpha start never reaches the checkout
    // the tests run in.
    work_orders_support::git(&factory.repo, &["init", "-q", "-b", "main"]);

    factory.set_factory(true).await;
    let failed = factory.until_state(&queued.id, TeamJobState::Failed).await;
    let note = failed.note.clone().unwrap_or_default();
    assert_eq!(
        serde_json::to_value(failed.note_kind).unwrap(),
        "folder_not_shared",
        "{failed:#?}"
    );
    assert!(note.contains("Alpha"), "whose: {note}");
    assert!(
        note.contains(factory.repo.to_str().unwrap()),
        "which folder: {note}"
    );
    assert!(
        !factory
            .workers
            .starts_within(&queued.id, Duration::from_secs(3))
            .await,
        "Alpha never starts on a folder it could not get"
    );
    let folder = repository(&factory).await;
    assert!(!has(&folder["instances"], factory.alpha), "{folder:#}");

    std::fs::remove_dir_all(&factory.repo).unwrap();
    std::fs::rename(&moved, &factory.repo).unwrap();
    factory.stop().await;
}
