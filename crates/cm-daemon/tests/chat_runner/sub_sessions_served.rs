//! Claude's sub-sessions on the daemon's own rules, through the chat service as the app drives
//! it: a start card that waits for Start or Skip, opens the sub-session in a host of the daemon's
//! own with its brief and reports its turns back to the parent; a start the person's own message
//! asked for; refusals; `list_sessions` and `send_to_session`; and a report that waits across a
//! restart of the daemon.

use cm_client::ChatWatchItem;
use cm_proto::ViewerPlace;
use cm_proto::chat::{ChatCommandResult, ChatRef};
use serde_json::{Value, json};

use crate::served::{Served, eventually, has, next, until};
use crate::support::{commands_until, event};

const BRIEF: &str = "Fix CI\n\nMake CI green";

/// The bridge's commands of `kind` so far, once there are `count`.
async fn sent(served: &Served, host: &str, kind: &str, count: usize) -> Vec<Value> {
    commands_until(&served.run.bridge(host), |_| true).await;
    let mut found = Vec::new();
    eventually(|| {
        let bridge = served.run.bridge(host);
        found = crate::support::parse_lines(
            &std::fs::read(bridge.join("commands.jsonl")).unwrap_or_default(),
        )
        .into_iter()
        .filter(|command| command["type"] == kind)
        .collect();
        let is_enough = found.len() >= count;
        async move { is_enough }
    })
    .await;
    found
}

/// The words put into the box so far, without what was only asked again when nothing was heard.
async fn filled(served: &Served, host: &str, count: usize) -> Vec<Value> {
    let bridge = served.run.bridge(host);
    let is_fill = |command: &Value| command["type"] == "fill_prompt" && command["over"].is_null();
    let is_enough =
        |commands: &[Value]| commands.iter().filter(|one| is_fill(one)).count() >= count;
    let mut found = Vec::new();
    eventually(|| {
        found = crate::support::parse_lines(
            &std::fs::read(bridge.join("commands.jsonl")).unwrap_or_default(),
        );
        let is_enough = is_enough(&found);
        async move { is_enough }
    })
    .await;
    found.retain(is_fill);
    found
}

fn start_request(id: &str, input: Value) -> Value {
    json!({"type": "permission", "id": id, "kind": "session", "tool": "mcp__cm__start_session",
        "input": input})
}

fn fix_ci(is_asked: bool) -> Value {
    json!({"title": "Fix CI", "prompt": "Make CI green", "context": "Read CLAUDE.md first.",
        "worktree": false, "folder": null, "isAsked": is_asked})
}

fn answer(card: &str, is_started: bool) -> Value {
    json!({"kind": "answer", "card": card, "answer": {"kind": "subSession", "isStarted": is_started}})
}

fn is_card(item: &ChatWatchItem, card: &str, state: &str) -> bool {
    has(item, |body| {
        body["item"]["id"] == card
            && body["item"]["body"]["kind"] == "card"
            && body["item"]["body"]["state"]["state"] == state
    })
}

/// The card's ask as it now stands, from the watch.
async fn card_ask(watch: &mut cm_client::ChatWatch, card: &str, state: &str) -> Value {
    let items = until(watch, |item| is_card(item, card, state)).await;
    let Some(ChatWatchItem::Events(batch)) = items.last() else {
        panic!("events");
    };
    batch
        .events
        .iter()
        .map(|event| serde_json::to_value(&event.body).unwrap())
        .rfind(|body| body["item"]["id"] == card)
        .unwrap()["item"]["body"]["ask"]
        .clone()
}

/// A parent conversation said hello and is watched as a tab.
async fn parent(served: &Served) -> (String, ChatRef, cm_client::ChatWatch) {
    let (host, started) = served.start_chat(json!({})).await;
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    served.hello(&host, 1, &started.chat.session).await;
    (host, started.chat, tab)
}

/// The host the daemon opened for a sub-session, once there is one besides `parent`.
async fn child_host(served: &Served, parent: &str) -> cm_proto::ChatHost {
    let deadline = tokio::time::Instant::now() + crate::support::WAIT;
    loop {
        let hosts = served.run.hosts().await;
        if let Some(host) = hosts.into_iter().find(|host| host.id != parent) {
            return host;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "a sub-session's host in time"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// What the parent's plugin was answered for `request`, as Claude reads it, and its label.
async fn answered(served: &Served, host: &str, request: &str) -> Value {
    let answers = sent(served, host, "answer", 1).await;
    let mut found = answers.into_iter().rfind(|answer| answer["id"] == request);
    if found.is_none() {
        let mut all = Vec::new();
        eventually(|| {
            all = crate::support::parse_lines(
                &std::fs::read(served.run.bridge(host).join("commands.jsonl")).unwrap_or_default(),
            );
            let is_there = all
                .iter()
                .any(|command| command["type"] == "answer" && command["id"] == request);
            async move { is_there }
        })
        .await;
        found = all
            .into_iter()
            .rfind(|command| command["type"] == "answer" && command["id"] == request);
    }
    found.unwrap()
}

/// The plugin took the daemon's answer, as the bridge says it did.
fn took(served: &Served, host: &str, answer: &Value) {
    served.run.say(
        host,
        &[
            json!({"type": "answered", "id": answer["id"], "decision": answer["decision"],
            "label": answer["label"]}),
        ],
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_waits_for_start_opens_the_sub_session_with_its_brief_and_reports_back() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served).await;

    served.run.say(&host, &[start_request("s-1", fix_ci(true))]);
    let ask = card_ask(&mut tab, "request-s-1", "pending").await;
    assert_eq!(
        (
            ask["kind"].as_str(),
            ask["title"].as_str(),
            ask["prompt"].as_str()
        ),
        (Some("subSession"), Some("Fix CI"), Some("Make CI green"))
    );
    assert_eq!(
        served.run.hosts().await.len(),
        1,
        "Claude's word alone starts nothing: the person sent no message"
    );

    let app = std::sync::Arc::clone(&served.app);
    let command = json!({"chat": chat, "key": "a1", "action": answer("request-s-1", true)});
    let pressed = tokio::spawn(async move {
        app.call::<cm_proto::method::ChatCommandSend>(serde_json::from_value(command).unwrap())
            .await
    });
    // The group's notes folder, which the parent's plugin makes, is named to both.
    let asked = sent(&served, &host, "notes_folder", 1).await;
    assert_eq!(asked[0]["group"], chat.session.as_str());
    let notes = format!(
        "/home/claude1/.local/share/claude-manager/session-notes/{}",
        chat.session
    );
    served.run.say(
        &host,
        &[json!({"type": "notes_folder", "requestId": asked[0]["requestId"], "path": notes})],
    );
    assert_eq!(pressed.await.unwrap().unwrap(), ChatCommandResult::Done);
    let reply = answered(&served, &host, "s-1").await;
    assert_eq!(reply["answers"]["notes"], notes.as_str());
    assert_eq!(reply["decision"], "allow");
    assert_eq!(reply["answers"]["outcome"], "started");
    assert_eq!(reply["answers"]["title"], "Fix CI");
    assert_eq!(reply["answers"]["worktree"], false);
    let child = reply["answers"]["id"].as_str().unwrap().to_owned();
    let label: Value = serde_json::from_str(reply["label"].as_str().unwrap()).unwrap();
    assert_eq!(
        label,
        json!({"kind": "subSession", "isStarted": true, "session": child})
    );

    // Taken by the plugin, the card says where it started.
    took(&served, &host, &reply);
    let ask = card_ask(&mut tab, "request-s-1", "answered").await;
    assert_eq!(ask["session"], child.as_str());

    // The sub-session runs in a host of the daemon's own, under the session Claude was given.
    let opened = child_host(&served, &host).await;
    assert_eq!(opened.record.0["madeFor"], "subSession");
    served.hello(&opened.id, 2, &child).await;
    let brief = sent(&served, &opened.id, "fill_prompt", 1).await;
    let text = brief[0]["text"].as_str().unwrap();
    assert!(text.starts_with(BRIEF), "{text}");
    assert!(text.contains(
        "Background from the conversation that started this one:\n\nRead CLAUDE.md first."
    ));
    assert!(text.contains("(Claude Manager: this is a sub-session started from the conversation"));
    assert!(text.trim_end().ends_with(&notes), "{text}");
    let member = sent(&served, &opened.id, "notes_member", 1).await;
    assert_eq!(
        (member[0]["group"].as_str(), member[0]["session"].as_str()),
        (Some(chat.session.as_str()), Some(child.as_str()))
    );

    // Its turn ends: the parent hears its last reply, as one message of the daemon's.
    served.run.say(
        &opened.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": child})),
            event(
                json!({"kind": "user", "text": text.trim_end(), "origin": "composer", "images": 0}),
            ),
            event(
                json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Done: CI is green."}),
            ),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let report = sent(&served, &host, "fill_prompt", 1).await;
    let report = report[0]["text"].as_str().unwrap();
    assert!(
        report.starts_with(&format!(
            "[Sub-session update]\n\n\"Fix CI\" (id {child}) finished a turn. Its last reply:\n> Done: CI is green."
        )),
        "{report}"
    );

    // Heard back in the parent, it is marked as the sub-sessions' report.
    served.run.say(
        &host,
        &[event(
            json!({"kind": "user", "text": report.trim_end(), "origin": "composer", "images": 0}),
        )],
    );
    until(&mut tab, |item| {
        has(item, |body| {
            body["item"]["body"]["kind"] == "user" && body["item"]["body"]["isReport"] == true
        })
    })
    .await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_skipped_start_opens_nothing_and_claude_is_told_so() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served).await;
    served
        .run
        .say(&host, &[start_request("s-2", fix_ci(false))]);
    card_ask(&mut tab, "request-s-2", "pending").await;
    served
        .command(&chat, "k1", answer("request-s-2", false), None)
        .await
        .unwrap();
    let reply = answered(&served, &host, "s-2").await;
    assert_eq!(
        (
            reply["decision"].as_str(),
            reply["answers"]["outcome"].as_str()
        ),
        (Some("deny"), Some("skipped"))
    );
    took(&served, &host, &reply);
    let ask = card_ask(&mut tab, "request-s-2", "answered").await;
    assert!(ask.get("session").is_none() && ask.get("refusal").is_none());
    // A second answer hears how it stands.
    let late = served
        .command(&chat, "k2", answer("request-s-2", true), None)
        .await
        .unwrap();
    assert!(
        matches!(late, ChatCommandResult::AlreadyAnswered { .. }),
        "{late:?}"
    );
    assert_eq!(served.run.hosts().await.len(), 1);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_own_message_lets_one_start_go_without_a_card_and_no_more() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served).await;
    // The person's message, typed in and heard back from Claude Code.
    served
        .command(
            &chat,
            "m1",
            json!({"kind": "send", "text": "split the CI work off", "images": [], "when": "queue"}),
            None,
        )
        .await
        .unwrap();
    sent(&served, &host, "fill_prompt", 1).await;
    served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": chat.session})),
            event(json!({"kind": "user", "text": "split the CI work off", "origin": "composer", "images": 0})),
            start_request("s-3", fix_ci(true)),
            start_request("s-4", fix_ci(true)),
        ],
    );
    let first = answered(&served, &host, "s-3").await;
    assert_eq!(first["answers"]["outcome"], "started");
    card_ask(&mut tab, "request-s-4", "pending").await;
    let commands = crate::support::parse_lines(
        &std::fs::read(served.run.bridge(&host).join("commands.jsonl")).unwrap(),
    );
    assert!(
        !commands
            .iter()
            .any(|command| command["type"] == "answer" && command["id"] == "s-4"),
        "one start for one message: the second waits on its card"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_out_of_bounds_is_refused_and_the_card_says_why() {
    let served = Served::start().await;
    let (host, _chat, mut tab) = parent(&served).await;
    served.run.say(
        &host,
        &[start_request("s-5", json!({"title": "  ", "prompt": "x"}))],
    );
    let reply = answered(&served, &host, "s-5").await;
    assert_eq!(reply["decision"], "deny");
    assert_eq!(reply["answers"]["outcome"], "refused");
    assert!(reply["message"].as_str().unwrap().contains("out of bounds"));
    took(&served, &host, &reply);
    let ask = card_ask(&mut tab, "request-s-5", "answered").await;
    assert_eq!(ask["refusal"], "invalid");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_with_every_conversation_running_is_refused_for_that_and_the_card_says_how_many() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served).await;
    while served.run.hosts().await.len() < cm_proto::MAX_CHAT_HOSTS {
        served.run.host().await;
    }
    served
        .run
        .say(&host, &[start_request("s-9", fix_ci(false))]);
    card_ask(&mut tab, "request-s-9", "pending").await;
    let app = std::sync::Arc::clone(&served.app);
    let command = json!({"chat": chat, "key": "a9", "action": answer("request-s-9", true)});
    let pressed = tokio::spawn(async move {
        app.call::<cm_proto::method::ChatCommandSend>(serde_json::from_value(command).unwrap())
            .await
    });
    let asked = sent(&served, &host, "notes_folder", 1).await;
    let notes = format!(
        "/home/claude1/.local/share/claude-manager/session-notes/{}",
        chat.session
    );
    served.run.say(
        &host,
        &[json!({"type": "notes_folder", "requestId": asked[0]["requestId"], "path": notes})],
    );
    assert_eq!(pressed.await.unwrap().unwrap(), ChatCommandResult::Done);
    let reply = answered(&served, &host, "s-9").await;
    assert_eq!(reply["decision"], "deny");
    assert_eq!(reply["answers"]["outcome"], "refused");
    let said = reply["message"].as_str().unwrap();
    assert!(
        said.contains(&format!(
            "at most {}, ended ones not counted",
            cm_proto::MAX_CHAT_HOSTS
        )),
        "{said}"
    );
    assert!(!said.contains("folder"), "not its folder: {said}");
    assert_eq!(served.run.hosts().await.len(), cm_proto::MAX_CHAT_HOSTS);
    took(&served, &host, &reply);
    let ask = card_ask(&mut tab, "request-s-9", "answered").await;
    assert_eq!(ask["refusal"], "chatLimit");
    assert_eq!(ask["limit"], cm_proto::MAX_CHAT_HOSTS);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_lists_its_sub_sessions_and_a_message_goes_to_one_from_the_parent() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served).await;
    served
        .run
        .say(&host, &[start_request("s-6", fix_ci(false))]);
    card_ask(&mut tab, "request-s-6", "pending").await;
    served
        .command(&chat, "k1", answer("request-s-6", true), None)
        .await
        .unwrap();
    let child = answered(&served, &host, "s-6").await["answers"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = child_host(&served, &host).await;
    served.hello(&opened.id, 2, &child).await;
    sent(&served, &opened.id, "fill_prompt", 1).await;

    served.run.say(
        &host,
        &[
            json!({"type": "permission", "id": "l-1", "kind": "sessions",
            "tool": "mcp__cm__list_sessions", "input": {}}),
        ],
    );
    let listed = answered(&served, &host, "l-1").await;
    assert_eq!(listed["decision"], "allow");
    let sessions = listed["answers"]["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["id"], child.as_str());
    assert_eq!(sessions[0]["title"], "Fix CI");

    // The brief is still on its way in: the message waits for it to go first.
    served.run.say(
        &host,
        &[
            json!({"type": "permission", "id": "m-1", "kind": "session_message",
            "tool": "mcp__cm__send_to_session",
            "input": {"session": child, "message": "Also check @lint"}}),
        ],
    );
    let messaged = answered(&served, &host, "m-1").await;
    assert_eq!(messaged["decision"], "allow");
    assert_eq!(messaged["answers"]["outcome"], "queued");
    served.run.say(
        &opened.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": child})),
            event(json!({"kind": "user", "text": BRIEF, "origin": "composer", "images": 0})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let fills = filled(&served, &opened.id, 2).await;
    let text = fills[1]["text"].as_str().unwrap();
    assert!(
        text.starts_with("[Message from the conversation that started this one,")
            && text.contains("Also check ＠lint"),
        "{text}"
    );

    served.run.say(
        &host,
        &[
            json!({"type": "permission", "id": "m-2", "kind": "session_message",
            "tool": "mcp__cm__send_to_session", "input": {"session": "nobody", "message": "hi"}}),
        ],
    );
    let refused = answered(&served, &host, "m-2").await;
    assert_eq!(refused["decision"], "deny");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_that_could_not_go_in_waits_across_a_restart() {
    let served = Served::start().await;
    let (host, chat, mut tab) = parent(&served).await;
    served
        .run
        .say(&host, &[start_request("s-7", fix_ci(false))]);
    card_ask(&mut tab, "request-s-7", "pending").await;
    served
        .command(&chat, "k1", answer("request-s-7", true), None)
        .await
        .unwrap();
    let child = answered(&served, &host, "s-7").await["answers"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = child_host(&served, &host).await;
    served.hello(&opened.id, 2, &child).await;
    sent(&served, &opened.id, "fill_prompt", 1).await;
    // The parent is busy with a turn of its own: the report waits.
    served.run.say(
        &host,
        &[event(
            json!({"kind": "turn_start", "turn": "p1", "session": chat.session}),
        )],
    );
    served.run.say(
        &opened.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": child})),
            event(json!({"kind": "user", "text": BRIEF, "origin": "composer", "images": 0})),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "All green."})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let kept = served
        .run
        .daemon
        .paths
        .data_dir()
        .join("sub_sessions")
        .join(format!("{}.json", chat.session));
    crate::support::file_until(&kept, |bytes| !bytes.is_empty()).await;
    drop(tab);

    // The daemon stops; taken up again, the parent hears the report.
    let served = served.restart().await;
    let resumed = json!({"resume": {"session": chat.session, "isFork": false}});
    let (again, _) = served.start_chat(resumed).await;
    served.hello(&again, 3, &chat.session).await;
    let fills = sent(&served, &again, "fill_prompt", 1).await;
    let report = fills.last().unwrap()["text"].as_str().unwrap();
    assert!(report.starts_with("[Sub-session update]"), "{report}");
    assert!(report.contains("> All green."), "{report}");
    eventually(|| {
        let kept = kept.clone();
        async move { !kept.exists() }
    })
    .await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_desktop_is_no_longer_handed_claudes_requests_of_the_app() {
    let served = Served::start().await;
    let (host, _chat, mut tab) = parent(&served).await;
    served.run.say(
        &host,
        &[
            json!({"type": "permission", "id": "l-2", "kind": "sessions",
            "tool": "mcp__cm__list_sessions", "input": {}}),
        ],
    );
    let listed = answered(&served, &host, "l-2").await;
    assert_eq!(listed["answers"]["sessions"], json!([]));
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(300);
    while let Ok(Some(item)) = tokio::time::timeout_at(deadline, tab.next_item()).await {
        assert!(
            !matches!(item, ChatWatchItem::AppRequest(_)),
            "the daemon answers it itself"
        );
    }
    served.stop().await;
}
