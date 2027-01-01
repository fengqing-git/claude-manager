//! A phone and a conversation that goes on in a copy for another account
//! (docs/cross-account.md): its row stands in the project and under the title of the one it goes
//! on from, and taken up again it runs in that one's folder, the only one `claude --resume`
//! finds it from.

use std::path::Path;

use cm_conversations::project_key;
use cm_store::{NewConversationCopy, Store};
use jiff::Timestamp;
use serde_json::json;

use crate::accounts::{account, record, synced};
use crate::common::canonical;
use crate::list::row;
use crate::resumed::{args_of, flag, host_of, resume};
use crate::setup::Computer;

const ORIGINAL: &str = "8a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const COPY: &str = "9a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const MADE_TITLE: &str = "Go on with the docs (Branch)";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_takes_up_a_copy_where_the_conversation_it_goes_on_from_ran() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    let below = format!("{folder}/docs");
    std::fs::create_dir(&below).unwrap();
    let library = run.daemon.home().join(".claude").join("projects");
    record(&library, &folder, ORIGINAL, "cli");
    // Made after a compaction, the copy holds nothing older than the work in a folder below.
    let said = json!({
        "type": "user", "uuid": "00000000-0000-4000-8000-000000000002", "parentUuid": null,
        "cwd": below, "timestamp": "2026-11-22T09:00:00.000Z", "entrypoint": "cli",
        "message": {"role": "user", "content": "Go on with the docs"}
    });
    let title = json!({"type": "custom-title", "customTitle": MADE_TITLE, "sessionId": COPY});
    let beside = library.join(project_key(&folder));
    std::fs::write(
        beside.join(format!("{COPY}.jsonl")),
        format!("{said}\n{title}\n"),
    )
    .unwrap();
    let copy = NewConversationCopy {
        session: COPY.into(),
        copied_from: ORIGINAL.into(),
        cwd: Some(folder.clone()),
        title: Some("Release desk".into()),
        is_title_custom: true,
        made_title: Some(MADE_TITLE.into()),
    };
    let mut store = Store::open(&run.daemon.paths.state_db()).unwrap();
    let is_new = store.copy_conversation(work, &copy, Timestamp::now());
    assert!(is_new.unwrap());

    let page = phone
        .call("list.get", json!({"account": work.to_string()}))
        .await
        .unwrap();
    let rows = page["rows"].as_array().unwrap();
    assert_eq!(row(rows, COPY)["title"], "Release desk", "{page}");
    assert_eq!(row(rows, COPY)["project"], row(rows, ORIGINAL)["project"]);

    let chat = json!({"instance": work.to_string(), "session": COPY});
    phone
        .call("chat.resume", resume(&chat, "p-copy", "carry on"))
        .await
        .unwrap();
    let args = args_of(&computer, 1).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(COPY));
    let host = host_of(&computer, COPY).await;
    assert_eq!(Path::new(&host.cwd), Path::new(&folder));
    computer.served.stop().await;
}
