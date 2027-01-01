//! A phone takes up again a conversation that ended (`chat.resume`, docs/daemon-chat/remote.md
//! 手機接續): before anyone types, its snapshot says whether it can; then one message starts a
//! `claude` that takes the session up (`--resume`) in a host the daemon makes for the phone,
//! under the account the conversation belongs to, in the folder it ran in, in the mode it last
//! ran in where the phone may start in it and else in `default`. The answer names the live
//! conversation the phone opens from then on. Sent again, or by two at once, it is one `claude`
//! and each message goes in once; a tab on the app's own engine keeps it; the computer takes it
//! up as a tab like any conversation a phone started; the daemon restarting after it leaves it
//! to be taken up again.

use std::path::Path;

use cm_proto::{ChatRecord, UpdateChatHost, ViewerPlace, method};
use cm_remote::api::{ApiError, BusyReason, Missing};
use serde_json::{Value, json};

use crate::accounts::{account, app_tab, record, synced};
use crate::served::{eventually, next};
use crate::setup::{Computer, PhoneLink};
use crate::support::{commands_until, contains, event, file_until};

const SHARED: &str = "6a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const HELD: &str = "7a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

pub fn is_added(kind: &'static str) -> impl Fn(&Value) -> bool {
    move |event| event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == kind
}

pub fn resume(chat: &Value, key: &str, text: &str) -> Value {
    json!({"chat": chat, "key": key, "text": text})
}

/// A turn in `session` on `host`'s bridge, told in the order the plugin tells of one: Claude Code
/// takes the message, its record holds it, the turn starts. What was said becomes the session's
/// own, which is what `--resume` takes up.
pub fn turn(computer: &Computer, host: &str, session: &str, turn: &str, said: &str, reply: &str) {
    computer.served.run.say(
        host,
        &[
            event(json!({"kind": "user", "text": said, "origin": "composer", "images": 0})),
            event(json!({"kind": "user_read", "text": said})),
            event(json!({"kind": "turn_start", "turn": turn, "session": session})),
            event(json!({"kind": "text", "turn": turn, "block": "b1", "text": reply})),
            event(json!({"kind": "turn_end", "turn": turn, "reason": "end_turn", "detail": ""})),
        ],
    );
}

/// The phone starts a conversation in the account's folder; its `claude` says hello and
/// answers.
pub async fn phone_starts(
    computer: &Computer,
    phone: &mut PhoneLink,
    mode: Option<&str>,
) -> (String, Value) {
    let described = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = described["accounts"][0]["id"].clone();
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    let mut start = json!({"account": account, "folder": folders["folders"][0]["id"],
        "key": "p-start", "text": "start from the phone"});
    if let Some(mode) = mode {
        start["mode"] = json!(mode);
    }
    let started = phone.call("chat.start", start).await.unwrap();
    let host = started["host"].as_str().unwrap().to_owned();
    let session = started["chat"]["session"].as_str().unwrap().to_owned();
    computer.served.hello(&host, 1, &session).await;
    commands_until(&computer.served.run.bridge(&host), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    // The runner presses Enter a moment after the box is filled; a `claude` that ends before
    // that leaves the message waiting.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    turn(
        computer,
        &host,
        &session,
        "t0",
        "start from the phone",
        "Started.",
    );
    // The fake bridge prints on a clock of its own, apart from the fake `claude`'s: a test that
    // ended `claude` now could end it before the daemon heard the turn, and the daemon would
    // rightly start it again as it first started (`--session-id`, asking the bridge to claim
    // it, which a real bridge turns into `--resume` once Claude Code wrote the session). The
    // turn is in once what the daemon keeps says the session is to be resumed.
    let kept = computer
        .served
        .run
        .daemon
        .paths
        .data_dir()
        .join("chats")
        .join(&host)
        .join("conversation.json");
    let resumable = format!("\"resume\":\"{session}\"");
    file_until(&kept, |bytes| contains(bytes, resumable.as_bytes())).await;
    (host, started["chat"].clone())
}

/// Ends the `run`th `claude` as the person quitting it would, and waits until the phone,
/// watching on `stream`, hears it runs nowhere: the status it said then.
pub async fn ends(computer: &Computer, phone: &mut PhoneLink, stream: u64, run: u32) -> Value {
    std::fs::write(
        computer.served.run.ctl_file(&format!("claude-{run}.exit")),
        "0",
    )
    .unwrap();
    let seen = phone
        .until(stream, |event| {
            event["kind"] == "statusChanged" && event["status"]["isLive"] == false
        })
        .await;
    seen.last().unwrap()["status"].clone()
}

/// The `run`th `claude`'s arguments.
pub async fn args_of(computer: &Computer, run: u32) -> Vec<String> {
    let bytes = file_until(
        &computer.served.run.ctl_file(&format!("claude-{run}.args")),
        |bytes| !bytes.is_empty(),
    )
    .await;
    serde_json::from_slice(&bytes).unwrap()
}

pub fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|at| args.get(at + 1).cloned())
}

/// The live host that runs `session` now.
pub async fn host_of(computer: &Computer, session: &str) -> cm_proto::ChatHost {
    let deadline = tokio::time::Instant::now() + crate::common::WAIT;
    loop {
        let found = computer.served.run.hosts().await.into_iter().find(|host| {
            host.state == cm_proto::ChatHostState::Live
                && host
                    .chat
                    .as_ref()
                    .is_some_and(|chat| chat.session == session)
        });
        if let Some(found) = found {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "no host runs it");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

pub fn no_claude(computer: &Computer, run: u32) {
    assert!(
        !computer
            .served
            .run
            .ctl_file(&format!("claude-{run}.args"))
            .exists(),
        "no `claude` number {run}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_takes_up_its_own_conversation_once_it_ended_and_hears_the_reply() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (first, chat) = phone_starts(&computer, &mut phone, None).await;
    let session = chat["session"].as_str().unwrap().to_owned();
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();

    // It ends; the phone hears before anyone types that it runs nowhere and can go on.
    let status = ends(&computer, &mut phone, stream, 1).await;
    assert_eq!(status["cannotSend"], "notRunning", "{status}");
    assert!(status.get("cannotResume").is_none(), "{status}");

    let resumed = phone
        .call("chat.resume", resume(&chat, "p-resume", "carry on"))
        .await
        .unwrap();
    assert_eq!(
        resumed["chat"], chat,
        "the same conversation, the same account"
    );
    assert_eq!(resumed["mode"], "default");
    assert!(resumed.get("previousMode").is_none(), "{resumed}");
    assert!(resumed.get("isJoined").is_none(), "{resumed}");
    assert_eq!(resumed["sent"]["outcome"], "queued", "{resumed}");
    let args = args_of(&computer, 2).await;
    assert_eq!(
        flag(&args, "--resume").as_deref(),
        Some(session.as_str()),
        "{args:?}"
    );
    assert_eq!(flag(&args, "--permission-mode").as_deref(), Some("default"));
    let host = host_of(&computer, &session).await;
    assert_ne!(host.id, first);
    assert_eq!(
        host.record.0,
        json!({"madeFor": "phone"}),
        "a phone's host, as its own start makes"
    );
    computer.served.hello(&host.id, 2, &session).await;
    commands_until(&computer.served.run.bridge(&host.id), |command| {
        command["type"] == "fill_prompt" && command["text"] == "carry on "
    })
    .await;
    // The host it ran in before went with it: nothing else will end it.
    eventually(|| async {
        !computer
            .served
            .run
            .hosts()
            .await
            .iter()
            .any(|listed| listed.id == first)
    })
    .await;

    // What the answer named opens live, and the reply comes down it.
    let opened = phone
        .call("chat.open", json!({"chat": resumed["chat"]}))
        .await
        .unwrap();
    assert_eq!(opened["opened"]["status"]["isLive"], true);
    assert!(opened["opened"]["status"].get("cannotSend").is_none());
    let stream = opened["subscription"].as_u64().unwrap();
    turn(
        &computer,
        &host.id,
        &session,
        "t1",
        "carry on",
        "Back at it.",
    );
    let seen = phone.until(stream, is_added("turnEnd")).await;
    assert!(Value::Array(seen).to_string().contains("Back at it."));
    let list = phone.call("chat.list", json!({})).await.unwrap();
    let listed = |part: &str| {
        list[part]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["chat"]["session"] == session.as_str())
            .count()
    };
    assert_eq!((listed("live"), listed("recent")), (1, 0), "{list}");

    // Its answer lost, the phone asks again: the first answer whole, one `claude`, the message
    // in once.
    let again = phone
        .call("chat.resume", resume(&chat, "p-resume", "carry on"))
        .await
        .unwrap();
    assert_eq!(again, resumed, "the first answer back");
    no_claude(&computer, 3);
    let commands = commands_until(&computer.served.run.bridge(&host.id), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    let carried = commands
        .iter()
        .filter(|command| {
            command["type"] == "fill_prompt"
                && command["over"].is_null()
                && command["text"] == "carry on "
        })
        .count();
    assert_eq!(carried, 1);

    // The computer takes it up as a tab, as any conversation a phone started: one `claude`.
    let record = json!({"v": 1, "tab": {"id": "t-taken", "order": 0, "title": "project",
        "resume": session}, "origin": "phone"});
    computer
        .served
        .app
        .call::<method::ChatHostUpdate>(UpdateChatHost {
            host: host.id.clone(),
            record: ChatRecord(record),
            revision: host.revision,
        })
        .await
        .unwrap();
    let live: cm_proto::chat::ChatRef = serde_json::from_value(chat.clone()).unwrap();
    let mut tab = computer.served.watch(&live, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    no_claude(&computer, 3);

    // The log says what the phone did.
    let activity = computer
        .served
        .app
        .call::<method::RemoteActivityList>(cm_proto::RemoteActivityQuery {
            phone: phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    let resumes = activity
        .iter()
        .filter(|entry| entry.action == cm_proto::RemoteAction::ResumeChat)
        .count();
    assert_eq!(resumes, 1, "the resend is not recorded again: {activity:?}");
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_of_the_new_engine_goes_on_in_a_mode_the_phone_may_use_also_after_a_restart() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    // A tab at the computer in `auto`, which this phone (no full access) may not start in.
    let (tab_host, started) = computer.served.start_chat(json!({"mode": "auto"})).await;
    let session = started.chat.session.clone();
    computer.served.hello(&tab_host, 1, &session).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    turn(
        &computer,
        &tab_host,
        &session,
        "t0",
        "from the tab",
        "Done.",
    );
    phone.until(stream, is_added("turnEnd")).await;
    let status = ends(&computer, &mut phone, stream, 1).await;
    assert!(status.get("cannotResume").is_none(), "{status}");

    let resumed = phone
        .call("chat.resume", resume(&chat, "p-auto", "go on"))
        .await
        .unwrap();
    assert_eq!(resumed["mode"], "default", "{resumed}");
    assert_eq!(resumed["previousMode"], "auto", "{resumed}");
    // The answer lost, the same key again: the phone still hears that the mode changed.
    let again = phone
        .call("chat.resume", resume(&chat, "p-auto", "go on"))
        .await
        .unwrap();
    assert_eq!(again, resumed, "the first answer back, whole");
    let args = args_of(&computer, 2).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(session.as_str()));
    assert_eq!(flag(&args, "--permission-mode").as_deref(), Some("default"));
    let host = host_of(&computer, &session).await;
    assert_ne!(host.id, tab_host);
    assert!(
        computer
            .served
            .run
            .hosts()
            .await
            .iter()
            .any(|listed| listed.id == tab_host),
        "the tab's own host stays the tab's"
    );
    computer.served.hello(&host.id, 2, &session).await;

    // The daemon restarts; the conversation it kept is taken up again from there.
    let mut computer = computer.restart().await;
    phone.relay = computer.relay().await;
    phone.connect().await;
    let opened = phone.call("chat.open", json!({"chat": chat})).await;
    // Without Claude Code's record the snapshot cannot be read here; what the daemon kept is.
    let _ = opened;
    let again = phone
        .call("chat.resume", resume(&chat, "p-again", "and again"))
        .await
        .unwrap();
    assert_eq!(again["chat"], chat);
    assert_eq!(again["mode"], "default");
    let args = args_of(&computer, 3).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(session.as_str()));
    let latest = host_of(&computer, &session).await;
    computer.served.hello(&latest.id, 3, &session).await;
    // The message that waited when the daemon stopped goes in too, first.
    commands_until(&computer.served.run.bridge(&latest.id), |command| {
        command["type"] == "fill_prompt" && command["text"] == "go on\n\nand again "
    })
    .await;
    eventually(|| async {
        !computer
            .served
            .run
            .hosts()
            .await
            .iter()
            .any(|listed| listed.id == host.id)
    })
    .await;
    computer.served.stop().await;
}

/// Taken up by a phone too, Claude goes on without asking, and the phone hears `default`, the
/// mode it knows: to it nothing changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_that_does_not_ask_goes_on_so_and_is_told_as_the_default() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (tab_host, started) = computer.served.start_chat(json!({"mode": "dontAsk"})).await;
    let session = started.chat.session.clone();
    computer.served.hello(&tab_host, 1, &session).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    turn(
        &computer,
        &tab_host,
        &session,
        "t0",
        "from the tab",
        "Done.",
    );
    phone.until(stream, is_added("turnEnd")).await;
    ends(&computer, &mut phone, stream, 1).await;

    let resumed = phone
        .call("chat.resume", resume(&chat, "p-quiet", "go on"))
        .await
        .unwrap();
    assert_eq!(resumed["mode"], "default", "{resumed}");
    assert!(resumed.get("previousMode").is_none(), "{resumed}");
    let args = args_of(&computer, 2).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(session.as_str()));
    assert_eq!(flag(&args, "--permission-mode").as_deref(), Some("dontAsk"));
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mode_the_phone_may_use_stands() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (_, chat) = phone_starts(&computer, &mut phone, Some("acceptEdits")).await;
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    ends(&computer, &mut phone, stream, 1).await;
    let resumed = phone
        .call("chat.resume", resume(&chat, "p-edits", "edit on"))
        .await
        .unwrap();
    assert_eq!(resumed["mode"], "acceptEdits", "{resumed}");
    assert!(resumed.get("previousMode").is_none());
    let args = args_of(&computer, 2).await;
    assert_eq!(
        flag(&args, "--permission-mode").as_deref(),
        Some("acceptEdits")
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_stands_in_the_way_is_said_before_anyone_types_and_refused_after() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (_, chat) = phone_starts(&computer, &mut phone, None).await;
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    ends(&computer, &mut phone, stream, 1).await;

    // The folder it ran in gone.
    let project = computer.served.run.project.path().to_owned();
    let moved = project.with_extension("moved");
    std::fs::rename(&project, &moved).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    assert_eq!(
        opened["opened"]["status"]["cannotResume"], "folderGone",
        "{opened}"
    );
    assert_eq!(
        phone
            .call("chat.resume", resume(&chat, "p-gone", "go"))
            .await,
        Err(ApiError::NotFound {
            what: Missing::Folder
        })
    );
    std::fs::rename(&moved, &project).unwrap();
    no_claude(&computer, 2);

    // A tab on the app's own engine holds another conversation of the account's.
    let run = &computer.served.run;
    synced(&run.client, account(&run.client, "Work").await).await;
    let folder = crate::common::canonical(run.project.path())
        .to_str()
        .unwrap()
        .to_owned();
    let library = run.daemon.home().join(".claude").join("projects");
    record(&library, &folder, HELD, "cli");
    let _bridge = app_tab(
        &computer.served.app,
        &run.daemon.paths.socket(),
        run.project.path(),
        HELD,
        "Work",
    )
    .await;
    let work = chat["instance"].clone();
    let held = json!({"instance": work, "session": HELD});
    let deadline = tokio::time::Instant::now() + crate::common::WAIT;
    loop {
        let opened = phone
            .call("chat.open", json!({"chat": held}))
            .await
            .unwrap();
        if opened["opened"]["status"]["cannotSend"] == "inUse" {
            assert!(opened["opened"]["status"].get("cannotResume").is_none());
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "{opened}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        phone
            .call("chat.resume", resume(&held, "p-held", "go"))
            .await,
        Err(ApiError::Busy {
            reason: BusyReason::InUse
        })
    );
    no_claude(&computer, 2);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_conversation_goes_on_under_its_account_once_however_many_ask() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    let other = crate::common::ready_instance(&run.client, "Work2")
        .await
        .instance
        .id;
    crate::common::share(&run.client, run.project.path(), other).await;
    for id in [work, other] {
        synced(&run.client, id).await;
    }
    let folder = crate::common::canonical(run.project.path())
        .to_str()
        .unwrap()
        .to_owned();
    let library = run.daemon.home().join(".claude").join("projects");
    // Only Claude Code's record of it: the newer account started it.
    let origins = computer.data().join("instances").join(other.to_string());
    std::fs::create_dir_all(&origins).unwrap();
    let origin = cm_conversations::Origin {
        session: SHARED.into(),
        project: cm_conversations::project_key(&folder),
        account: other.to_string(),
        at: 1,
    };
    std::fs::write(origins.join("conversation-origins.jsonl"), origin.line()).unwrap();
    record(&library, &folder, SHARED, "cli");
    let asked = json!({"instance": work.to_string(), "session": SHARED});
    let opened = phone
        .call("chat.open", json!({"chat": asked}))
        .await
        .unwrap();
    assert_eq!(
        opened["opened"]["status"]["cannotSend"], "notRunning",
        "{opened}"
    );
    assert!(
        opened["opened"]["status"].get("cannotResume").is_none(),
        "{opened}"
    );

    // Two at once, under the account that only sees it: one `claude`, under the one it belongs to.
    let answers = phone
        .call_many(&[
            ("chat.resume", resume(&asked, "p-one", "first")),
            ("chat.resume", resume(&asked, "p-two", "second")),
        ])
        .await;
    let answers: Vec<Value> = answers.into_iter().map(Result::unwrap).collect();
    let owner = json!({"instance": other.to_string(), "session": SHARED});
    for answer in &answers {
        assert_eq!(answer["chat"], owner, "{answer}");
        assert!(answer.get("unsent").is_none(), "{answer}");
    }
    assert_eq!(
        answers
            .iter()
            .filter(|answer| answer["isJoined"] == true)
            .count(),
        1,
        "{answers:?}"
    );
    let args = args_of(&computer, 1).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(SHARED));
    let host = host_of(&computer, SHARED).await;
    assert_eq!(host.instance, other, "the account it belongs to");
    assert_eq!(
        Path::new(&host.cwd),
        Path::new(&folder),
        "the folder it ran in"
    );
    computer.served.hello(&host.id, 1, SHARED).await;
    commands_until(&computer.served.run.bridge(&host.id), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    no_claude(&computer, 2);
    computer.served.stop().await;
}
