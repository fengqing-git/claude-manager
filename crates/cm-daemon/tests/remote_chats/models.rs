//! What an account's Claude Code offers reaches every place a model is chosen, whatever that is.
//! Here it answers `initialize` with a model and a level this app has never heard of
//! (`models.json`), and the desktop's list, a new conversation, one taken up again, a fork, a
//! member's card and a phone all have them, right after a restart too. A reading asks for the
//! list alone, one at a time, and a Claude Code that knows no such request leaves the families
//! without a version, never one that may be wrong.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::ChatWatchItem;
use cm_daemon::testing::age_claude_models;
use cm_model::InstanceId;
use cm_proto::chat::{ChatControls, ChatOpened, ChatRef, ModelChoice};
use cm_proto::{ClaudeModels, ClaudeModelsQuery, Event, StartInstance, ViewerPlace, method};
use serde_json::{Value, json};

use crate::common::next_event;
use crate::served::{Served, events, eventually, next, until};
use crate::setup::{Computer, Players};
use crate::support::{NEXT, SESSION, event, file_until, parse_lines};

const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const NEW_LEVELS: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "ultra"];
const THIRD: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn row(alias: &str, version: &str, efforts: &[&str]) -> Value {
    let name = format!("{}{}", alias[..1].to_uppercase(), &alias[1..]);
    json!({
        "value": alias, "resolvedModel": format!("claude-{alias}-{}", version.replace('.', "-")),
        "displayName": name, "description": format!("{name} {version} · Best of all · $1/$2 per Mtok"),
        "supportsEffort": !efforts.is_empty(), "supportedEffortLevels": efforts,
        "supportsFastMode": alias == "opus",
    })
}

/// A Claude Code of a later day, whose Opus is `opus`.
fn later(opus: &str) -> Value {
    let mut default = row("opus", opus, &NEW_LEVELS);
    default["value"] = json!("default");
    default["displayName"] = json!("Default (recommended)");
    json!([
        default,
        row("opus", opus, &NEW_LEVELS),
        row("sonnet", "5.6", &LEVELS),
        row("haiku", "6", &[]),
    ])
}

fn answers(ctl: &Path, models: &Value) {
    std::fs::write(ctl.join("models.tmp"), models.to_string()).unwrap();
    std::fs::rename(ctl.join("models.tmp"), ctl.join("models.json")).unwrap();
}

async fn computer(models: &Value) -> Computer {
    let computer = Computer::start_with(|ctl| {
        answers(ctl, models);
        Players::scripted(ctl)
    })
    .await;
    start(&computer.served).await;
    computer
}

/// Only an account that runs is asked what its Claude Code offers.
async fn start(served: &Served) {
    let start = StartInstance {
        instance: "Work".into(),
        wait: true,
    };
    served
        .app
        .call::<method::InstanceStart>(start)
        .await
        .unwrap();
}

async fn offered(served: &Served) -> ClaudeModels {
    let query = ClaudeModelsQuery {
        instance: "Work".into(),
        engine: None,
    };
    served
        .app
        .call::<method::ClaudeModelsGet>(query)
        .await
        .unwrap()
}

/// The desktop's list once its Opus is `label`.
async fn offered_until(served: &Served, label: &str) -> ClaudeModels {
    eventually(|| async { offered(served).await.models[0].label == label }).await;
    offered(served).await
}

fn labels(models: &[ModelChoice], is_older: bool) -> Vec<&str> {
    models
        .iter()
        .filter(|model| model.is_older == is_older)
        .map(|model| model.label.as_str())
        .collect()
}

/// How Claude Code was asked, each time.
fn asked(served: &Served) -> Vec<Value> {
    parse_lines(&std::fs::read(ctl(served).join("asked")).unwrap_or_default())
}

fn ctl(served: &Served) -> PathBuf {
    served.run.ctl.path().to_owned()
}

/// The controls of `chat` as a window that opens it is given them.
async fn controls(served: &Served, chat: &ChatRef) -> ChatControls {
    let mut watch = served.watch(chat, "models", ViewerPlace::Preview).await;
    loop {
        if let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut watch).await {
            return snapshot.controls;
        }
    }
}

fn assert_offers_the_later_model(models: &[ModelChoice], place: &str) {
    let opus = models.iter().find(|model| model.id == "opus");
    let opus = opus.unwrap_or_else(|| panic!("{place}: {models:?}"));
    assert_eq!(opus.label, "Opus 6", "{place}");
    assert_eq!(opus.model.as_deref(), Some("claude-opus-6"), "{place}");
    assert_eq!(opus.efforts.as_deref().unwrap(), NEW_LEVELS, "{place}");
}

fn hello(session: &str) -> Value {
    hello_on(session, "claude-opus-6")
}

fn hello_on(session: &str, model: &str) -> Value {
    json!({"type": "hello", "protocol": 2, "cli": "2.1.399", "model": model,
        "effort": "ultra", "session": session, "plugin": "1.0.0"})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_and_a_level_of_a_later_day_are_offered_everywhere() {
    let mut computer = computer(&later("6")).await;
    let served = &computer.served;
    let desktop = offered_until(served, "Opus 6").await;
    assert_offers_the_later_model(&desktop.models, "the desktop");
    assert_eq!(
        labels(&desktop.models, false),
        ["Opus 6", "Sonnet 5.6", "Haiku 6"]
    );
    assert_eq!(
        labels(&desktop.models, true),
        ["Opus 5.5", "Sonnet 5.5", "Opus 5", "Sonnet 5", "Opus 4.8"]
    );
    assert_eq!(desktop.default_model.as_deref(), Some("claude-opus-6"));
    assert_eq!(desktop.models[0].has_fast, Some(true));
    assert_eq!(desktop.models[2].efforts, Some(Vec::new()));

    // New, started with what only the later Claude Code knows; taken up again; and a fork.
    let choice = json!({"model": "opus", "effort": "ultra"});
    let (host, started) = served.start_chat(choice).await;
    let args = file_until(&served.run.ctl_file("claude-1.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    for pair in [["--model", "opus"], ["--effort", "ultra"]] {
        assert!(args.windows(2).any(|two| two == pair), "{args:?}");
    }
    let given = controls(served, &started.chat).await;
    assert_offers_the_later_model(&given.models, "a new conversation");
    assert_eq!(given.efforts, NEW_LEVELS);
    served.run.say(&host, &[hello(SESSION)]);
    for (session, is_fork) in [(NEXT, false), (THIRD, true)] {
        let resume = json!({"resume": {"session": session, "isFork": is_fork}});
        let (_, started) = served.start_chat(resume).await;
        let given = controls(served, &started.chat).await;
        assert_offers_the_later_model(&given.models, "one taken up again");
    }

    // A phone: what a new conversation may start with, and what a member's card may choose.
    let mut phone = computer.pair().await;
    let described = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = described["accounts"][0]["id"].clone();
    let options = phone
        .call("account.options", json!({"account": account}))
        .await
        .unwrap();
    let names: Vec<&str> = options["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|model| model["label"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Opus 6", "Sonnet 5.6", "Haiku 6"], "{options}");
    let choices = phone
        .call(
            "crew.memberChoices",
            json!({"worker": {"account": account}}),
        )
        .await
        .unwrap();
    let opus = &choices["models"][0];
    assert_eq!(
        (&opus["id"], &opus["label"]),
        (&json!("opus"), &json!("Opus 6"))
    );
    assert_eq!(opus["efforts"], json!(NEW_LEVELS), "{choices}");
    let earlier = choices["models"].as_array().unwrap().iter();
    assert!(
        earlier
            .clone()
            .any(|model| model["id"] == "claude-opus-4-8"),
        "a card may keep an earlier one: {choices}"
    );

    // A phone that kept its choice from before the list changed names a model in full.
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    let start = |key: &str, model: &str| {
        json!({"account": account, "folder": folders["folders"][0]["id"], "key": key,
            "text": "go", "model": model})
    };
    for (key, model) in [("p1", "claude-opus-6"), ("p2", "claude-opus-4-8")] {
        let started = phone.call("chat.start", start(key, model)).await;
        assert!(started.is_ok(), "{model}: {started:?}");
    }
    let started = phone.call("chat.start", start("p3", "claude-opus-9")).await;
    assert!(started.is_err(), "{started:?}");

    // Every question was the one that costs nothing: no message, no record, no hook of a person.
    // The second is for the version the first conversation said, news to the list.
    eventually(|| async { asked(&computer.served).len() == 2 }).await;
    for question in asked(&computer.served) {
        let said = parse_lines(question["input"].as_str().unwrap().as_bytes());
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0]["request"], json!({"subtype": "initialize"}));
        let args = question["args"].as_array().unwrap();
        for flag in ["-p", "--no-session-persistence", "--strict-mcp-config"] {
            assert!(args.contains(&json!(flag)), "{args:?}");
        }
    }
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_heard_is_there_right_after_a_restart() {
    let computer = computer(&later("6")).await;
    offered_until(&computer.served, "Opus 6").await;
    // From here on Claude Code says nothing more.
    std::fs::write(ctl(&computer.served).join("models.hold"), "").unwrap();
    let computer = computer.restart().await;
    let served = &computer.served;
    let desktop = offered(served).await;
    assert_offers_the_later_model(&desktop.models, "the desktop");
    assert!(desktop.read_at.is_some());
    let (_, started) = served.start_chat(json!({})).await;
    let given = controls(served, &started.chat).await;
    assert_offers_the_later_model(&given.models, "a new conversation");
    std::fs::remove_file(ctl(served).join("models.hold")).unwrap();
    computer.served.stop().await;
}

/// Claude Code updates itself while its account runs. The first conversation on the new one says
/// its version as it links, and what that one offers is there without a restart of anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_code_that_updated_itself_is_asked_again_once() {
    let computer = computer(&later("6")).await;
    let served = &computer.served;
    offered_until(served, "Opus 6").await;
    answers(&ctl(served), &later("6.1"));
    let (host, _) = served.start_chat(json!({})).await;
    file_until(&served.run.ctl_file("claude-1.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    let before = offered(served).await;
    assert_eq!(before.models[0].label, "Opus 6", "nothing said so yet");
    served.run.say(&host, &[hello(SESSION)]);
    let now = offered_until(served, "Opus 6.1").await;
    assert_eq!(labels(&now.models, true)[0], "Opus 6");
    assert_eq!(asked(served).len(), 2);

    // As after a `/clear`.
    served.run.say(&host, &[hello(NEXT)]);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(asked(served).len(), 2, "the same version is no news");
    computer.served.stop().await;
}

/// A conversation the person goes on with after an update or a restart runs on the model it had:
/// a phone is told what new ones start with, not that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_taken_up_again_says_nothing_of_the_accounts_default() {
    let mut computer = computer(&later("6")).await;
    offered_until(&computer.served, "Opus 6").await;
    let mut phone = computer.pair().await;
    let described = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = json!({"account": described["accounts"][0]["id"]});
    let served = &computer.served;
    let starts = [
        (
            json!({"resume": {"session": NEXT, "isFork": false}}),
            "opus",
        ),
        (json!({}), "sonnet"),
    ];
    for (run, (start, expected)) in starts.into_iter().enumerate() {
        let (host, started) = served.start_chat(start).await;
        let args = format!("claude-{}.args", run + 1);
        file_until(&served.run.ctl_file(&args), |bytes| !bytes.is_empty()).await;
        let session = started.chat.session.clone();
        served
            .run
            .say(&host, &[hello_on(&session, "claude-sonnet-5-6")]);
        eventually(|| async {
            let model = controls(served, &started.chat).await.model;
            model.as_deref() == Some("claude-sonnet-5-6")
        })
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let options = phone.call("account.options", account.clone()).await;
        assert_eq!(options.unwrap()["model"], expected, "conversation {run}");
    }
    computer.served.stop().await;
}

/// The menu that opens on an old list shows it at once, and the new one once it was read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_old_list_is_read_again_behind_whoever_looks_at_it() {
    let computer = computer(&later("6")).await;
    let served = &computer.served;
    let first = offered_until(served, "Opus 6").await;
    let account: InstanceId = first.instance;
    let (host, started) = served.start_chat(json!({"model": "opus"})).await;
    file_until(&served.run.ctl_file("claude-1.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    served.run.say(&host, &[hello(&started.chat.session)]);
    // Read again for the version it says, before anything here is counted.
    eventually(|| async { offered(served).await.read_at != first.read_at }).await;
    let mut watch = served.watch(&started.chat, "w1", ViewerPlace::Tab).await;
    let listener = served.run.daemon.client().await;
    let mut heard = listener.subscribe(None).await.unwrap();

    let hold = ctl(served).join("models.hold");
    std::fs::write(&hold, "").unwrap();
    answers(&ctl(served), &later("6.1"));
    age_claude_models(computer.data(), account).unwrap();
    for _ in 0..5 {
        let old = offered(served).await;
        assert_eq!(old.models[0].label, "Opus 6", "the old one, at once");
    }
    eventually(|| async { asked(served).len() == 3 }).await;
    for _ in 0..5 {
        offered(served).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(asked(served).len(), 3, "one at a time");
    std::fs::remove_file(&hold).unwrap();

    let changed = next_event(&mut heard, |event| {
        matches!(event, Event::ClaudeModelsChanged(_))
    })
    .await;
    let Event::ClaudeModelsChanged(now) = changed else {
        unreachable!()
    };
    assert_eq!(now.instance, account);
    assert_eq!(labels(&now.models, false)[0], "Opus 6.1");
    assert_eq!(
        labels(&now.models, true)[0],
        "Opus 6",
        "the one it replaced stays to be chosen"
    );
    // The conversation that runs offers it too, without being opened again.
    let items = until(&mut watch, |item| {
        events(std::slice::from_ref(item)).iter().any(|event| {
            matches!(&event.body, cm_proto::chat::ChatEventBody::ControlsChanged { controls }
                if controls.models[0].label == "Opus 6.1")
        })
    })
    .await;
    assert!(!items.is_empty());
    assert_eq!(
        asked(served).len(),
        3,
        "read once, whoever looked meanwhile"
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_code_that_says_nothing_leaves_the_families_without_a_version() {
    let computer = Computer::start().await;
    let served = &computer.served;
    start(served).await;
    eventually(|| async { asked(served).len() == 1 }).await;
    let desktop = offered(served).await;
    assert_eq!(
        labels(&desktop.models, false),
        ["Opus", "Sonnet", "Fable", "Haiku"]
    );
    assert_eq!(desktop.read_at, None);
    // Conversations work all the same, with the usual efforts.
    let (host, started) = served.start_chat(json!({"model": "sonnet"})).await;
    served.hello(&host, 1, SESSION).await;
    let given = controls(served, &started.chat).await;
    assert_eq!(given.efforts, LEVELS);
    assert_eq!(labels(&given.models, false)[1], "Sonnet");
    served.run.say(
        &host,
        &[event(
            json!({"kind": "models", "options": ["opus", "sonnet"]}),
        )],
    );
    computer.served.stop().await;
}
