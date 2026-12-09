//! The sub-session rules the app's `subSessionGuards`, `subSessionTaskLimit` and
//! `subSessionPlaythrough` tests held it to, now the daemon's, on its runners: starts asked for
//! too fast, a limit the person set and the place a sub-session that ended frees, what a
//! sub-session inherits from its parent, a folder not shared with the account, a report held
//! back while something is written in the parent's box, a sub-session that ended before its task
//! went in, and a team's conversation that keeps no card.

use std::time::Duration;

use cm_daemon::testing::ProbeLaunch;
use cm_proto::chat::{ChatEventBody, ItemBody};
use cm_proto::{
    ChatRecord, InstancePatch, TaskLimitChange, UpdateChatHost, UpdateInstance, ViewerPlace, method,
};
use serde_json::{Value, json};

use crate::served::{Served, eventually, has, next, until};
use crate::support::{Run, SESSION, event, file_until, open, parse_lines};

fn start_request(id: &str, input: Value) -> Value {
    json!({"type": "permission", "id": id, "kind": "session", "tool": "mcp__cm__start_session",
        "input": input})
}

fn fix_ci() -> Value {
    json!({"title": "Fix CI", "prompt": "Make CI green", "context": "", "worktree": false,
        "folder": null, "isAsked": false})
}

fn commands(served: &Served, host: &str) -> Vec<Value> {
    parse_lines(&std::fs::read(served.run.bridge(host).join("commands.jsonl")).unwrap_or_default())
}

/// What the plugin of `host` was answered for request `id`, once it was.
async fn answered(served: &Served, host: &str, id: &str) -> Value {
    let mut found = None;
    eventually(|| {
        found = commands(served, host)
            .into_iter()
            .rfind(|command| command["type"] == "answer" && command["id"] == id);
        let is_there = found.is_some();
        async move { is_there }
    })
    .await;
    found.unwrap()
}

/// The `fill_prompt`s `host`'s plugin was sent so far.
fn fills(served: &Served, host: &str) -> Vec<String> {
    commands(served, host)
        .into_iter()
        .filter(|command| command["type"] == "fill_prompt")
        .filter_map(|command| command["text"].as_str().map(str::to_owned))
        .collect()
}

async fn parent(
    served: &Served,
    extra: Value,
) -> (String, cm_proto::chat::ChatRef, cm_client::ChatWatch) {
    let (host, started) = served.start_chat(extra).await;
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    served.hello(&host, 1, &started.chat.session).await;
    (host, started.chat, tab)
}

/// Waits until the tab shows start card `card` waiting.
async fn card_shows(tab: &mut cm_client::ChatWatch, card: &str) {
    until(tab, |item| {
        has(item, |body| {
            body["item"]["id"] == card && body["item"]["body"]["state"]["state"] == "pending"
        })
    })
    .await;
}

async fn press(served: &Served, chat: &cm_proto::chat::ChatRef, key: &str, card: &str) {
    let action = json!({"kind": "answer", "card": card,
        "answer": {"kind": "subSession", "isStarted": true}});
    served.command(chat, key, action, None).await.unwrap();
}

/// The host the daemon opened for the sub-session started under `session`.
async fn child_host(served: &Served, session: &str) -> String {
    let mut found = None;
    eventually(|| {
        let hosts = served.run.hosts();
        let session = session.to_owned();
        async move {
            hosts.await.into_iter().any(|host| {
                host.chat
                    .as_ref()
                    .is_some_and(|chat| chat.session == session)
            })
        }
    })
    .await;
    for host in served.run.hosts().await {
        if host
            .chat
            .as_ref()
            .is_some_and(|chat| chat.session == session)
        {
            found = Some(host.id);
        }
    }
    found.unwrap()
}

/// The arguments `claude` number `run` was started with.
async fn args_of(served: &Served, run: u32) -> Vec<String> {
    let bytes = file_until(
        &served.run.ctl_file(&format!("claude-{run}.args")),
        |bytes| !bytes.is_empty(),
    )
    .await;
    serde_json::from_slice(&bytes).unwrap()
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|at| args.get(at + 1))
        .map(String::as_str)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ninth_start_asked_for_within_ten_minutes_is_refused_with_the_numbers() {
    let served = Served::start().await;
    let (host, _, _tab) = parent(&served, json!({})).await;
    let asked: Vec<Value> = (1..=9)
        .map(|n| start_request(&format!("r-{n}"), fix_ci()))
        .collect();
    served.run.say(&host, &asked);
    let refused = answered(&served, &host, "r-9").await;
    assert_eq!(refused["decision"], "deny");
    assert_eq!(refused["answers"]["outcome"], "refused");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("at most 8 may be asked for in 10 minutes"),
        "{refused}"
    );
    let label: Value = serde_json::from_str(refused["label"].as_str().unwrap()).unwrap();
    assert_eq!(label["refusal"], "rate");
    assert!(
        !commands(&served, &host)
            .iter()
            .any(|command| command["type"] == "answer" && command["id"] == "r-8"),
        "the eighth waits on its card"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_limit_the_person_set_caps_sub_sessions_and_one_that_ended_frees_its_place() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served, json!({})).await;
    let instance = served.run.hosts().await[0].instance;
    served
        .app
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: instance,
            patch: InstancePatch {
                task_limit: Some(TaskLimitChange::Set(1)),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();

    // The person's own conversation takes no place: the first one starts.
    served.run.say(&host, &[start_request("s-1", fix_ci())]);
    card_shows(&mut tab, "request-s-1").await;
    press(&served, &chat, "k1", "request-s-1").await;
    let started = answered(&served, &host, "s-1").await;
    assert_eq!(started["answers"]["outcome"], "started");
    let child = started["answers"]["id"].as_str().unwrap().to_owned();
    args_of(&served, 2).await;

    served.run.say(&host, &[start_request("s-2", fix_ci())]);
    let refused = answered(&served, &host, "s-2").await;
    assert_eq!(
        refused["message"],
        "This conversation already has 1 sub-session running and may have at most 1 at once, \
         as the person set it; wait for one to end, or the person can close some."
    );

    // It ends before its task went in: the parent hears so, and its place is free again.
    std::fs::write(served.run.ctl_file("claude-2.exit"), "0").unwrap();
    let mut told = Vec::new();
    eventually(|| {
        told = fills(&served, &host);
        let is_told = told
            .iter()
            .any(|text| text.starts_with("[Sub-session update]"));
        async move { is_told }
    })
    .await;
    assert!(
        told.iter().any(|text| text.contains(&format!(
            "\"Fix CI\" (id {child}) closed before its task could go in; it did not work on it."
        ))),
        "{told:?}"
    );
    served.run.say(
        &host,
        &[
            event(
                json!({"kind": "user", "text": told.last().unwrap().trim_end(),
                "origin": "composer", "images": 0}),
            ),
            start_request("s-3", fix_ci()),
        ],
    );
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        !commands(&served, &host)
            .iter()
            .any(|command| command["type"] == "answer" && command["id"] == "s-3"),
        "an ended sub-session no longer counts against the limit: the card waits"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_session_starts_in_its_parents_mode_with_its_model_and_effort() {
    let served = Served::start().await;
    let extra = json!({"mode": "acceptEdits", "model": "sonnet", "effort": "low"});
    let (host, chat, mut tab) = parent(&served, extra).await;
    let parents = args_of(&served, 1).await;
    served.run.say(&host, &[start_request("s-1", fix_ci())]);
    card_shows(&mut tab, "request-s-1").await;
    press(&served, &chat, "k1", "request-s-1").await;
    answered(&served, &host, "s-1").await;
    let childs = args_of(&served, 2).await;
    assert_eq!(flag(&childs, "--permission-mode"), Some("acceptEdits"));
    for name in ["--model", "--effort"] {
        assert_eq!(flag(&childs, name), flag(&parents, name), "{name}");
    }
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_not_shared_with_the_account_is_refused() {
    let served = Served::start().await;
    let (host, _, _tab) = parent(&served, json!({})).await;
    let mut elsewhere = fix_ci();
    elsewhere["folder"] = json!("/private/var/empty");
    served.run.say(&host, &[start_request("s-1", elsewhere)]);
    let refused = answered(&served, &host, "s-1").await;
    assert_eq!(refused["decision"], "deny");
    assert_eq!(
        refused["message"],
        "That folder is not shared with this account."
    );
    assert_eq!(served.run.hosts().await.len(), 1);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_waits_while_words_or_images_are_in_the_parents_box() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served, json!({})).await;
    served.run.say(&host, &[start_request("s-1", fix_ci())]);
    card_shows(&mut tab, "request-s-1").await;
    press(&served, &chat, "k1", "request-s-1").await;
    let child = answered(&served, &host, "s-1").await["answers"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = child_host(&served, &child).await;
    served.hello(&opened, 2, &child).await;

    let write = async |chat_part: Value| {
        let held = served
            .run
            .hosts()
            .await
            .into_iter()
            .find(|listed| listed.id == host)
            .unwrap();
        let mut record = held.record.0.clone();
        record["chat"] = chat_part;
        served
            .app
            .call::<method::ChatHostUpdate>(UpdateChatHost {
                host: host.clone(),
                record: ChatRecord(record),
                revision: held.revision,
            })
            .await
            .unwrap();
    };
    write(json!({"v": 2, "draft": "and also", "rewind": null})).await;
    served.run.say(
        &opened,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": child})),
            event(json!({"kind": "user", "text": "Fix CI\n\nMake CI green", "origin": "composer", "images": 0})),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Green."})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    tokio::time::sleep(Duration::from_millis(2000)).await;
    assert!(
        fills(&served, &host).is_empty(),
        "never over the person's words"
    );
    write(json!({"v": 2, "draft": "", "hasAttachments": true, "rewind": null})).await;
    tokio::time::sleep(Duration::from_millis(2000)).await;
    assert!(fills(&served, &host).is_empty(), "nor over an image alone");
    write(json!({"v": 2, "draft": "", "rewind": null})).await;
    let mut told = Vec::new();
    eventually(|| {
        told = fills(&served, &host);
        let is_told = !told.is_empty();
        async move { is_told }
    })
    .await;
    assert!(told[0].starts_with("[Sub-session update]"), "{told:?}");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_teams_conversation_keeps_no_card_for_a_sub_session_it_asks_for() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat_with(&host.id, ProbeLaunch::New(SESSION.into()), |setup| {
            setup.lead = Some(Duration::from_secs(30));
        })
        .await;
    let mut viewer = open(&mut probe).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(
        &host.id,
        &[
            crate::support::hello(SESSION),
            start_request("s-1", fix_ci()),
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "On it."})),
        ],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ItemAdded { item }
                    if matches!(item.body, ItemBody::Assistant { .. }))
            })
        })
        .await;
    assert!(
        !viewer.has(|body| matches!(body, ChatEventBody::ItemAdded { item }
            if matches!(item.body, ItemBody::Card(_)))),
        "no card waits in a team's conversation, as before"
    );
    run.stop().await;
}
