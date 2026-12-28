//! An account's list on a phone, the whole way: the conversations Claude Code keeps in the
//! library, titled and nested as the app's sidebar shows them; the phone renaming and pinning
//! through the same store the app reads; and the app's own renames reaching the phone's stream.

use std::time::Duration;

use cm_proto::{
    Event, InstanceTarget, LinkConversation, RenameConversation, StartInstance, method,
};
use cm_remote::api::{ApiError, OpenPlace, PhoneCapability};
use serde_json::{Value, json};

use crate::accounts::{account, record, synced};
use crate::common::{WAIT, canonical, next_event};
use crate::real_plugin::allow_full_access;
use crate::resumed::{ends, host_of, resume, turn};
use crate::setup::{Computer, PhoneLink};
use crate::support::commands_until;
use crate::terminal::typed_until;

const FIRST: &str = "5a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const SECOND: &str = "6a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

pub fn row<'a>(rows: &'a [Value], session: &str) -> &'a Value {
    rows.iter()
        .find(|row| row["chat"]["session"] == session)
        .unwrap_or_else(|| panic!("{session} is not listed"))
}

/// The row of `session` the list stream says next that `wanted` takes.
pub async fn told(
    phone: &mut PhoneLink,
    stream: u64,
    session: &str,
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let wait = async {
        loop {
            let batch = phone.next_event(stream).await;
            for change in batch["changes"].as_array().cloned().unwrap_or_default() {
                if change["kind"] == "row"
                    && change["row"]["chat"]["session"] == session
                    && wanted(&change["row"])
                {
                    return change["row"].clone();
                }
            }
        }
    };
    tokio::time::timeout(WAIT, wait)
        .await
        .expect("the change was told")
}

/// The batch the list stream says next that holds a change `wanted` takes.
async fn batch_with(phone: &mut PhoneLink, stream: u64, wanted: impl Fn(&Value) -> bool) -> Value {
    let wait = async {
        loop {
            let batch = phone.next_event(stream).await;
            let changes = batch["changes"].as_array().cloned().unwrap_or_default();
            if changes.iter().any(&wanted) {
                return batch;
            }
        }
    };
    tokio::time::timeout(WAIT, wait)
        .await
        .expect("the change was told")
}

async fn labels(computer: &Computer) -> Value {
    let labels = computer
        .served
        .run
        .client
        .call::<method::ConversationsLabels>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    serde_json::to_value(labels.labels).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_reads_and_changes_the_list_the_app_shows() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    record(&library, &folder, SECOND, "cli");
    run.client
        .call::<method::ConversationsLink>(LinkConversation {
            instance: "Work".into(),
            session: SECOND.into(),
            parent: Some(FIRST.into()),
            title: Some("Write the tests".into()),
        })
        .await
        .unwrap();

    let watching = phone
        .call("list.watch", json!({"account": work.to_string()}))
        .await
        .unwrap();
    let stream = watching["subscription"].as_u64().unwrap();
    let page = phone
        .call("list.get", json!({"account": work.to_string()}))
        .await
        .unwrap();
    let rows = page["rows"].as_array().cloned().unwrap();
    assert_eq!(row(&rows, FIRST)["title"], format!("about {FIRST}"));
    assert_eq!(row(&rows, FIRST)["titleFrom"], "said");
    assert_eq!(row(&rows, SECOND)["parent"], FIRST);
    assert_eq!(row(&rows, SECOND)["title"], "Write the tests");
    let project = page["projects"][0].clone();
    assert_eq!(project["conversations"], 1, "the sub-session hangs under");
    assert!(
        !page.to_string().contains(&folder),
        "no path goes to the phone: {page}"
    );
    let path = phone
        .call(
            "list.path",
            json!({"account": work.to_string(), "project": project["id"]}),
        )
        .await
        .unwrap();
    let name = folder.rsplit('/').next().unwrap();
    assert!(path["path"].as_str().unwrap().ends_with(name), "{path}");

    // The phone's change is the app's.
    phone
        .call(
            "list.rename",
            json!({"chat": {"instance": work.to_string(), "session": FIRST},
                   "title": "從手機改的"}),
        )
        .await
        .unwrap();
    let renamed = told(&mut phone, stream, FIRST, |row| {
        row["title"] == "從手機改的"
    })
    .await;
    assert_eq!(renamed["titleFrom"], "custom");
    assert_eq!(renamed["automatic"], format!("about {FIRST}"));
    phone
        .call(
            "list.pin",
            json!({"chat": {"instance": work.to_string(), "session": FIRST}, "pinned": true}),
        )
        .await
        .unwrap();
    let shown = labels(&computer).await;
    assert_eq!(
        shown,
        json!([{"session": FIRST, "title": "從手機改的", "pinned": true}])
    );
    // Its project now holds only the pinned one and what hangs under it: the sidebar names it
    // beside the pinned row and lists it under no project, so it stays, with none of its own,
    // out of the order.
    let batch = batch_with(&mut phone, stream, |change| {
        change["kind"] == "row"
            && change["row"]["chat"]["session"] == FIRST
            && change["row"]["pin"] == 0
    })
    .await;
    let changes = batch["changes"].as_array().cloned().unwrap();
    assert!(
        changes
            .iter()
            .all(|change| change["kind"] != "projectRemoved"),
        "{batch}"
    );
    let kept = changes
        .iter()
        .find(|change| change["kind"] == "project")
        .unwrap_or_else(|| panic!("the project is told: {batch}"));
    assert_eq!(kept["project"]["id"], project["id"]);
    assert_eq!(kept["project"]["conversations"], 0);
    let order = changes
        .iter()
        .find(|change| change["kind"] == "order")
        .unwrap_or_else(|| panic!("the order is told: {batch}"));
    assert_eq!(order["projects"], json!([]));
    let again = phone
        .call("list.get", json!({"account": work.to_string()}))
        .await
        .unwrap();
    let rows = again["rows"].as_array().cloned().unwrap();
    assert_eq!(row(&rows, FIRST)["project"], project["id"]);
    let named = again["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|listed| listed["id"] == project["id"])
        .unwrap_or_else(|| panic!("the pinned one's project is named: {again}"))
        .clone();
    assert_eq!(named["conversations"], 0);
    assert_eq!(named["name"], project["name"]);

    // The app's change reaches the phone.
    computer
        .served
        .run
        .client
        .call::<method::ConversationsRename>(RenameConversation {
            instance: "Work".into(),
            session: SECOND.into(),
            title: Some("From the app".into()),
        })
        .await
        .unwrap();
    told(&mut phone, stream, SECOND, |row| {
        row["title"] == "From the app"
    })
    .await;

    // Deleting asks for every switch.
    assert_eq!(
        phone
            .call(
                "list.delete",
                json!({"chat": {"instance": work.to_string(), "session": SECOND},
                       "confirm": true}),
            )
            .await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        })
    );
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// A phone reading the list does not stand for the app's windows: a conversation that came is
/// still told to them, though the phone read it first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_app_hears_of_a_new_conversation_a_phone_read_first() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    // The app's sidebar has the list.
    run.client
        .call::<method::ConversationsIndex>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    let windows = run.daemon.client().await;
    let mut events = windows.subscribe(None).await.unwrap();

    record(&library, &folder, SECOND, "cli");
    // The phone reads until it has it, well before the computer looks again on its own.
    let read = async {
        loop {
            let page = phone
                .call("list.get", json!({"account": work.to_string()}))
                .await
                .unwrap();
            let rows = page["rows"].as_array().cloned().unwrap_or_default();
            if rows.iter().any(|row| row["chat"]["session"] == SECOND) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(WAIT, read)
        .await
        .expect("the phone reads the new one");
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// This computer's own Claude Code is looked for where the daemon reads the conversations, the
/// test's home here: while it has the conversation open the list and the app's sidebar say it
/// runs, a delete waits, and nothing is removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_waits_while_this_computers_claude_code_has_it_open() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    let sessions = run.daemon.home().join(".claude").join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join("1.json"),
        json!({"pid": std::process::id(), "sessionId": FIRST, "status": "idle"}).to_string(),
    )
    .unwrap();
    // Deleting needs the account's Linux running.
    run.client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    // The list says what the delete finds: it runs, here as in the app's sidebar.
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let page = phone
            .call("list.get", json!({"account": work.to_string()}))
            .await
            .unwrap();
        if row(page["rows"].as_array().unwrap(), FIRST)["state"] == "idle" {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "not running: {page}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let index = run
        .client
        .call::<method::ConversationsIndex>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    let indexed = index
        .conversations
        .iter()
        .find(|conversation| conversation.session == FIRST)
        .unwrap();
    assert!(indexed.is_open, "the app's sidebar marks it running");
    allow_full_access(&computer, &phone).await;
    let delete = json!({"chat": {"instance": work.to_string(), "session": FIRST}, "confirm": true});
    let refused = async {
        loop {
            match phone.call("list.delete", delete.clone()).await {
                Err(ApiError::NotAllowed { .. }) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                other => return other,
            }
        }
    };
    let refused = tokio::time::timeout(WAIT, refused)
        .await
        .expect("full access applied");
    assert_eq!(
        refused,
        Err(ApiError::ChatOpen {
            place: OpenPlace::ThisComputer,
            account: None
        })
    );
    let page = phone
        .call("list.get", json!({"account": work.to_string()}))
        .await
        .unwrap();
    row(page["rows"].as_array().unwrap(), FIRST);
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// The app's windows read the list again and again, as one in front does every minute and on
/// coming to the front (here every quarter second): a conversation that came still reaches a
/// phone's list within seconds, though a window read it first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_hears_of_a_new_conversation_a_window_read_first() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    let watching = phone
        .call("list.watch", json!({"account": work.to_string()}))
        .await
        .unwrap();
    let stream = watching["subscription"].as_u64().unwrap();
    phone
        .call("list.get", json!({"account": work.to_string()}))
        .await
        .unwrap();
    let window = run.daemon.client().await;
    let reading = tokio::spawn(async move {
        loop {
            window
                .call::<method::ConversationsIndex>(InstanceTarget {
                    instance: "Work".into(),
                })
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
    record(&library, &folder, SECOND, "cli");
    let came = told(&mut phone, stream, SECOND, |_| true).await;
    reading.abort();
    assert_eq!(came["title"], format!("about {SECOND}"));
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// The entry of `session` the computer's stream says next that `wanted` takes.
pub async fn entry_told(
    phone: &mut PhoneLink,
    stream: u64,
    session: &str,
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + WAIT;
    while tokio::time::Instant::now() < deadline {
        phone.idle(Duration::from_millis(100)).await;
        while let Some(at) = phone.events.iter().position(|(on, _)| *on == stream) {
            let (_, event) = phone.events.remove(at).unwrap();
            if event["kind"] != "chatListChanged" || event["entry"]["chat"]["session"] != session {
                continue;
            }
            if wanted(&event["entry"]) {
                return event["entry"].clone();
            }
            seen.push((
                event["entry"]["state"].clone(),
                event["entry"]["title"].clone(),
            ));
        }
    }
    panic!("not told; its entries said {seen:?}")
}

/// `chat.list`'s live entry of `session`.
pub async fn live_entry(phone: &mut PhoneLink, session: &str) -> Value {
    let list = phone.call("chat.list", json!({})).await.unwrap();
    row(list["live"].as_array().unwrap(), session).clone()
}

/// A conversation the computer runs goes by the title of its row in the list wherever else a
/// phone sees it, `chat.list` and the computer's stream, not by what its runner calls it (its
/// folder, then the first thing said since it was taken up); a name the person gives it reaches
/// the stream at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_conversation_goes_by_its_rows_title_wherever_a_phone_sees_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    let watching = phone.call("computer.watch", json!({})).await.unwrap();
    let stream = watching["subscription"].as_u64().unwrap();
    let chat = json!({"instance": work.to_string(), "session": FIRST});
    phone
        .call("chat.resume", resume(&chat, "p-titled", "carry on"))
        .await
        .unwrap();
    let host = host_of(&computer, FIRST).await;
    computer.served.hello(&host.id, 1, FIRST).await;
    commands_until(&computer.served.run.bridge(&host.id), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    // Its turn comes of its Enter, a moment after the box is filled: heard of before that, the
    // daemon would still wait for one.
    typed_until(&computer, 1, b"\r").await;
    turn(&computer, &host.id, FIRST, "t1", "carry on", "Back at it.");
    let rows_title = format!("about {FIRST}");
    entry_told(&mut phone, stream, FIRST, |entry| {
        entry["state"] == "idle" && entry["title"] == rows_title.as_str()
    })
    .await;
    let listed = live_entry(&mut phone, FIRST).await;
    assert_eq!(listed["title"], rows_title.as_str(), "{listed}");
    let list = phone
        .call("list.get", json!({"account": work.to_string()}))
        .await
        .unwrap();
    assert_eq!(
        row(list["rows"].as_array().unwrap(), FIRST)["title"],
        rows_title.as_str()
    );

    phone
        .call("list.rename", json!({"chat": chat, "title": "Mine"}))
        .await
        .unwrap();
    entry_told(&mut phone, stream, FIRST, |entry| entry["title"] == "Mine").await;
    assert_eq!(live_entry(&mut phone, FIRST).await["title"], "Mine");
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// A conversation a phone starts in one of the list's projects is marked as the phone's
/// (`origin`) once its plugin named its session, on the fake build's scripted runners (the
/// phone's hold) as on the daemon's own: they take the host as the daemon's runner does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_a_phone_starts_from_the_list_is_the_phones_in_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    let runners = cm_daemon::testing::script_chats(
        computer.data(),
        Duration::from_secs(60),
        Duration::from_millis(50),
    )
    .unwrap();
    let account = json!({"account": work.to_string()});
    let list = phone.call("list.get", account.clone()).await.unwrap();
    let project = list["projects"][0]["id"].clone();
    let started = phone
        .call(
            "list.start",
            json!({"account": work.to_string(), "project": project, "key": "p-here",
                   "text": "start here"}),
        )
        .await
        .unwrap();
    let chat: cm_proto::chat::ChatRef = serde_json::from_value(started["chat"].clone()).unwrap();
    let session = chat.session.clone();
    let conversation = runners.find(&chat).expect("a scripted runner runs it");
    let [ready, mut hello] = cm_daemon::testing::ready_and_hello();
    hello["session"] = json!(session);
    conversation.lines([ready, hello]);

    let deadline = tokio::time::Instant::now() + WAIT;
    let listed = loop {
        let list = phone.call("list.get", account.clone()).await.unwrap();
        let rows = list["rows"].as_array().cloned().unwrap_or_default();
        let found = rows
            .iter()
            .find(|row| row["chat"]["session"] == session.as_str())
            .cloned();
        if let Some(found) = found
            && found["origin"]["kind"] == "phone"
        {
            break found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "not the phone's: {rows:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let rows = phone
        .call(
            "list.rows",
            json!({"account": work.to_string(), "project": listed["project"], "offset": 0}),
        )
        .await
        .unwrap();
    assert_eq!(
        row(rows["rows"].as_array().unwrap(), &session)["origin"],
        json!({"kind": "phone"})
    );
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// A conversation that waits on the person when its account stops ends with its host on the fake
/// build's scripted runners too (the phone's hold), as on the daemon's own: its row no longer
/// waits, nor does the account.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_waiting_when_its_account_stops_waits_no_more() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    let runners = cm_daemon::testing::script_chats(
        computer.data(),
        Duration::from_secs(60),
        Duration::from_millis(50),
    )
    .unwrap();
    // Running, as an account whose Linux an idle stop ends.
    run.client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    let account = json!({"account": work.to_string()});
    let folders = phone.call("folder.list", account.clone()).await.unwrap();
    let started = phone
        .call(
            "chat.start",
            json!({"account": work.to_string(), "folder": folders["folders"][0]["id"],
                   "key": "p-asks", "text": "list the files"}),
        )
        .await
        .unwrap();
    let chat: cm_proto::chat::ChatRef = serde_json::from_value(started["chat"].clone()).unwrap();
    let session = chat.session.clone();
    let conversation = runners.find(&chat).expect("a scripted runner runs it");
    let [ready, mut hello] = cm_daemon::testing::ready_and_hello();
    hello["session"] = json!(session);
    conversation.lines([
        ready,
        hello,
        json!({"type": "turn_start", "turn": "t1", "session": session}),
        json!({"type": "permission", "id": "p1", "kind": "permission", "tool": "Bash",
               "input": {"command": "ls"}, "canRemember": false}),
    ]);
    let state_of = |list: &Value| {
        list["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["chat"]["session"] == session.as_str())
            .map(|row| row["state"].clone())
    };
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let list = phone.call("list.get", account.clone()).await.unwrap();
        if state_of(&list) == Some(json!("needsApproval")) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never waits: {list}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    run.client
        .call::<method::InstanceStop>(cm_proto::StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    // Its host ends as the daemon's runners' do when their programs end with the account.
    let deadline = tokio::time::Instant::now() + WAIT;
    let host = loop {
        let hosts = run
            .client
            .call::<method::ChatHostList>(cm_proto::ChatHostQuery {
                instance: Some(work.to_string()),
                ..cm_proto::ChatHostQuery::default()
            })
            .await
            .unwrap();
        let host = hosts
            .into_iter()
            .find(|host| {
                host.chat
                    .as_ref()
                    .is_some_and(|chat| chat.session == session)
            })
            .expect("its host is kept");
        if host.state != cm_proto::ChatHostState::Live {
            break host;
        }
        assert!(tokio::time::Instant::now() < deadline, "its host goes on");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(
        serde_json::to_value(host.state).unwrap(),
        json!({"kind": "ended", "endedBy": "instance_stopping"})
    );
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let list = phone.call("list.get", account.clone()).await.unwrap();
        let live = phone.call("chat.list", json!({})).await.unwrap();
        let is_live = live["live"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| entry["chat"]["session"] == session.as_str());
        let state = state_of(&list);
        if !is_live && state.as_ref().is_none_or(|state| *state != "needsApproval") {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "still waits: {state:?} {live}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let overview = phone.call("accounts.overview", json!({})).await.unwrap();
    let summary = overview["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|summary| summary["id"] == work.to_string())
        .unwrap();
    assert_eq!(
        summary["work"]["waiting"].as_u64().unwrap_or(0),
        0,
        "the account waits on nobody: {summary}"
    );
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// The phone takes up `FIRST`, which the account started in the library as a phone's start does
/// (its Linux wrote the record, its origin log says so), and its `claude` (the first) runs: the
/// account, the conversation and its host.
async fn phone_runs_first(
    computer: &Computer,
    phone: &mut PhoneLink,
) -> (cm_model::InstanceId, Value, String) {
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    let origins = computer.data().join("instances").join(work.to_string());
    std::fs::create_dir_all(&origins).unwrap();
    let origin = cm_conversations::Origin {
        session: FIRST.into(),
        project: cm_conversations::project_key(&folder),
        account: work.to_string(),
        at: 1,
    };
    std::fs::write(origins.join("conversation-origins.jsonl"), origin.line()).unwrap();
    let chat = json!({"instance": work.to_string(), "session": FIRST});
    phone
        .call("chat.resume", resume(&chat, "p-phones", "carry on"))
        .await
        .unwrap();
    let host = host_of(computer, FIRST).await;
    computer.served.hello(&host.id, 1, FIRST).await;
    commands_until(&computer.served.run.bridge(&host.id), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    (work, chat, host.id)
}

/// `FIRST`'s row in the account's list once `wanted` takes its origin, within [`WAIT`].
async fn origin_until(
    phone: &mut PhoneLink,
    work: cm_model::InstanceId,
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let list = phone
            .call("list.get", json!({"account": work.to_string()}))
            .await
            .unwrap();
        let rows = list["rows"].as_array().cloned().unwrap_or_default();
        if let Some(found) = rows.iter().find(|row| row["chat"]["session"] == FIRST)
            && wanted(&found["origin"])
        {
            return found.clone();
        }
        assert!(tokio::time::Instant::now() < deadline, "{rows:?}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Who started `FIRST` as the app's sidebar reads it once nothing runs it for a phone.
async fn indexed_origin(computer: &Computer) -> Option<cm_proto::ConversationStart> {
    computer
        .served
        .run
        .client
        .call::<method::ConversationsIndex>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .conversations
        .into_iter()
        .find(|conversation| conversation.session == FIRST)
        .expect("listed")
        .origin
}

/// The account's host of `FIRST`, as the app lists it.
async fn host_of_first(computer: &Computer, work: cm_model::InstanceId) -> cm_proto::ChatHost {
    computer
        .served
        .run
        .client
        .call::<method::ChatHostList>(cm_proto::ChatHostQuery {
            instance: Some(work.to_string()),
            ..cm_proto::ChatHostQuery::default()
        })
        .await
        .unwrap()
        .into_iter()
        .find(|host| host.chat.as_ref().is_some_and(|chat| chat.session == FIRST))
        .expect("its host is kept")
}

/// A conversation a phone started is the phone's in the list only while the computer runs it
/// for the phone, as the app's sidebar marks it: not once its `claude` ended, though the phone
/// still looks at it and its host is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phones_conversation_is_the_phones_only_while_the_computer_runs_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (work, chat, _) = phone_runs_first(&computer, &mut phone).await;
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    origin_until(&mut phone, work, |origin| {
        *origin == json!({"kind": "phone"})
    })
    .await;

    ends(&computer, &mut phone, stream, 1).await;
    let host = host_of_first(&computer, work).await;
    assert!(!host.runs_conversation(FIRST), "{host:?}");
    let row = origin_until(&mut phone, work, |origin| origin.is_null()).await;
    assert_eq!(row["state"], "finished", "{row}");
    assert_eq!(
        indexed_origin(&computer).await,
        None,
        "the sidebar marks no one either"
    );
    assert!(
        !host_of_first(&computer, work)
            .await
            .runs_conversation(FIRST),
        "the host is still kept, not running"
    );
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// The daemon restarted: the host of a phone's conversation is kept, ended, and the
/// conversation is no longer the phone's in the list, as in the app's sidebar.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phones_conversation_is_not_the_phones_once_the_daemon_restarted() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (work, _, host) = phone_runs_first(&computer, &mut phone).await;
    origin_until(&mut phone, work, |origin| {
        *origin == json!({"kind": "phone"})
    })
    .await;

    let mut computer = computer.restart().await;
    phone.relay = computer.relay().await;
    phone.connect().await;
    let kept = host_of_first(&computer, work).await;
    assert_eq!(kept.id, host, "the same host, kept");
    assert!(!kept.runs_conversation(FIRST), "{kept:?}");
    origin_until(&mut phone, work, |origin| origin.is_null()).await;
    assert_eq!(
        indexed_origin(&computer).await,
        None,
        "the sidebar marks no one either"
    );
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// A conversation the daemon runs for a phone, deleted from the phone once it agreed to end
/// it: the daemon's runner lets go first, so it is not taken up again on a record that is
/// gone, and the conversation leaves the list, `chat.list` and the computer's hosts, as it is
/// in none of the app's sidebar.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_the_daemon_runs_is_gone_once_deleted() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    run.client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    let account = json!({"account": work.to_string()});
    let list = phone.call("list.get", account.clone()).await.unwrap();
    let project = list["projects"][0]["id"].clone();
    let started = phone
        .call(
            "list.start",
            json!({"account": work.to_string(), "project": project, "key": "p-gone",
                   "text": "hi"}),
        )
        .await
        .unwrap();
    let chat = started["chat"].clone();
    let session = chat["session"].as_str().unwrap().to_owned();
    let host = host_of(&computer, &session).await;
    computer.served.hello(&host.id, 1, &session).await;
    // The phone looks at it, which keeps a conversation that ended.
    phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let is_there = |list: &Value, live: &Value| {
        let rows = list["rows"].as_array().cloned().unwrap_or_default();
        let is_listed = rows
            .iter()
            .any(|row| row["chat"]["session"] == session.as_str());
        let is_live = live["live"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| entry["chat"]["session"] == session.as_str());
        (is_listed, is_live)
    };
    let list = phone.call("list.get", account.clone()).await.unwrap();
    let live = phone.call("chat.list", json!({})).await.unwrap();
    assert_eq!(is_there(&list, &live), (true, true), "{list}");

    allow_full_access(&computer, &phone).await;
    let delete = json!({"chat": chat, "confirm": true});
    let refused = async {
        loop {
            match phone.call("list.delete", delete.clone()).await {
                Err(ApiError::NotAllowed { .. }) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                other => return other,
            }
        }
    };
    let refused = tokio::time::timeout(WAIT, refused)
        .await
        .expect("full access applied");
    assert_eq!(
        refused,
        Err(ApiError::ChatOpen {
            place: OpenPlace::Linux,
            account: None
        }),
        "the daemon runs it in Linux"
    );
    let mut stop = delete.clone();
    stop["stop"] = json!(true);
    phone.call("list.delete", stop).await.unwrap();

    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let list = phone.call("list.get", account.clone()).await.unwrap();
        let live = phone.call("chat.list", json!({})).await.unwrap();
        if is_there(&list, &live) == (false, false) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "still there: {list} {live}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let hosts = run
        .client
        .call::<method::ChatHostList>(cm_proto::ChatHostQuery {
            instance: Some(work.to_string()),
            ..cm_proto::ChatHostQuery::default()
        })
        .await
        .unwrap();
    assert!(
        hosts.iter().all(|listed| listed.id != host.id),
        "its host went with it: {hosts:?}"
    );
    // Nothing takes it up again.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        !computer.served.run.ctl_file("claude-2.args").exists(),
        "no `claude` started again"
    );
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}

/// As a phone does on a computer: it starts a conversation from the list, goes straight into
/// it, and Claude Code writes its record a few seconds later. The list it watches hears of the
/// new row while it looks at the conversation, and the row stays once the record is read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_that_goes_into_the_conversation_it_started_still_hears_its_row() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    run.client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, FIRST, "cli");
    let account = json!({"account": work.to_string()});
    let watching = phone.call("list.watch", account.clone()).await.unwrap();
    let stream = watching["subscription"].as_u64().unwrap();
    let list = phone.call("list.get", account.clone()).await.unwrap();
    let project = list["projects"][0]["id"].clone();
    let started = phone
        .call(
            "list.start",
            json!({"account": work.to_string(), "project": project, "key": "p-into",
                   "text": "hi"}),
        )
        .await
        .unwrap();
    let chat = started["chat"].clone();
    let session = chat["session"].as_str().unwrap().to_owned();
    phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let host = host_of(&computer, &session).await;
    computer.served.hello(&host.id, 1, &session).await;
    let row = told(&mut phone, stream, &session, |_| true).await;
    assert_eq!(row["origin"], json!({"kind": "phone"}), "{row}");

    // Claude Code's record of it comes in Linux a few seconds later.
    tokio::time::sleep(Duration::from_secs(3)).await;
    record(&library, &folder, &session, "cli");
    let row = told(&mut phone, stream, &session, |row| {
        row["titleFrom"] == "said"
    })
    .await;
    assert_eq!(row["title"], format!("about {session}"), "{row}");
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}
