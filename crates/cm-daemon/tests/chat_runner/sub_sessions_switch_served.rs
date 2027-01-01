//! Another model and effort for sub-sessions that are open (`src/chat/sub_sessions/switching.rs`),
//! through the chat service as the plugin and the app drive it. Claude asks for it in a turn the
//! person's own message began, or the person does in the conversation's model menu; an idle one
//! switches at once, any other before its next message, and each says how it came out.

use std::sync::Arc;
use std::time::Duration;

use cm_daemon::testing::ChatNow;
use cm_proto::chat::{ChatRef, ConversationState, REPORT_HEAD};
use cm_proto::{
    ClaudeModelsQuery, StartInstance, SubSessionModels, SubSessionSwitchOutcome as Outcome,
    SubSessionSwitches, method,
};
use serde_json::{Value, json};

use crate::served::{Served, eventually};
use crate::support::{event, parse_lines};

pub const OPUS: &str = "claude-opus-5-6";
const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
pub const SWITCH_ALL: &str = "Switch all sub-sessions to Opus 5.6 at extra";
/// Long enough for anything that should not happen to have happened.
pub const QUIET: Duration = Duration::from_millis(700);
/// As many sub-sessions show what chance may hide in one.
const SEVERAL: usize = 5;

/// A conversation that runs, and which of the test's Claude Codes is its own.
struct Chat {
    host: String,
    chat: ChatRef,
    run: u32,
}

impl Chat {
    fn id(&self) -> &str {
        &self.chat.session
    }
}

/// A conversation on Opus 5.5 at `high` whose sub-sessions start the same, in an account whose
/// Claude Code offers Opus 5.6, Sonnet 5.6 and Haiku 5.5.
struct Parent {
    served: Served,
    own: Chat,
    runs: u32,
}

fn offered(alias: &str, version: &str, efforts: &[&str]) -> Value {
    let name = format!("{}{}", alias[..1].to_uppercase(), &alias[1..]);
    json!({
        "value": alias, "resolvedModel": format!("claude-{alias}-{}", version.replace('.', "-")),
        "displayName": name, "description": format!("{name} {version} · Best of all"),
        "supportsEffort": !efforts.is_empty(), "supportedEffortLevels": efforts,
        "supportsFastMode": alias == "opus",
    })
}

pub async fn offer_models(served: &Served) {
    let models = json!([
        offered("opus", "5.6", &LEVELS),
        offered("sonnet", "5.6", &LEVELS[..3]),
        offered("haiku", "5.5", &[]),
    ]);
    let staged = served.run.ctl_file("models.tmp");
    std::fs::write(&staged, models.to_string()).unwrap();
    std::fs::rename(staged, served.run.ctl_file("models.json")).unwrap();
    let start = StartInstance {
        instance: "Work".into(),
        wait: true,
    };
    let app = &served.app;
    app.call::<method::InstanceStart>(start).await.unwrap();
    eventually(|| async {
        let query = ClaudeModelsQuery {
            instance: "Work".into(),
            engine: None,
        };
        let offered = app.call::<method::ClaudeModelsGet>(query).await.unwrap();
        offered.models[0].label == "Opus 5.6"
    })
    .await;
}

pub fn turn_start(turn: &str) -> Value {
    json!({"kind": "turn_start", "turn": turn})
}

pub fn turn_end(turn: &str) -> Value {
    json!({"kind": "turn_end", "turn": turn, "reason": "end_turn", "detail": ""})
}

pub fn user(text: &str, origin: &str) -> Value {
    json!({"kind": "user", "text": text, "origin": origin, "images": 0})
}

pub fn words(turn: &str, text: &str) -> Value {
    json!({"kind": "text", "turn": turn, "block": format!("b-{turn}"), "text": text})
}

impl Parent {
    async fn start() -> Self {
        let served = Served::start().await;
        offer_models(&served).await;
        Self::open(served, json!({}), 0).await
    }

    /// The conversation, after `runs` Claude Codes of the test's.
    async fn open(served: Served, extra: Value, runs: u32) -> Self {
        let (host, started) = served.start_chat(extra).await;
        let own = Chat {
            host,
            chat: started.chat,
            run: runs + 1,
        };
        served.hello(&own.host, own.run, own.id()).await;
        Self {
            served,
            own,
            runs: runs + 1,
        }
    }

    /// A sub-session, whose Claude Code is not up yet.
    async fn starting(&mut self, extra: Value) -> Chat {
        let mut start = json!({"parent": self.own.id()});
        if let (Some(start), Some(extra)) = (start.as_object_mut(), extra.as_object()) {
            start.extend(extra.clone());
        }
        let (host, started) = self.served.start_chat(start).await;
        self.runs += 1;
        Chat {
            host,
            chat: started.chat,
            run: self.runs,
        }
    }

    async fn child(&mut self) -> Chat {
        let child = self.starting(json!({})).await;
        self.served.hello(&child.host, child.run, child.id()).await;
        child
    }

    /// One in the middle of a turn.
    async fn working_child(&mut self) -> Chat {
        let child = self.child().await;
        self.says(&child, [turn_start("t1"), user("go", "composer")]);
        self.until(&child, |now| now.status.state != ConversationState::Idle)
            .await;
        child
    }

    /// Several of them, while the conversation is in a turn of its own: what they report waits.
    async fn several_working(&mut self) -> Vec<Chat> {
        let mut children = Vec::new();
        for _ in 0..SEVERAL {
            children.push(self.working_child().await);
        }
        self.person_says("Go on");
        let is_working = |now: &ChatNow| now.status.state != ConversationState::Idle;
        self.until(&self.own, is_working).await;
        children
    }

    /// The plugin of `chat` says so.
    fn says(&self, chat: &Chat, events: impl IntoIterator<Item = Value>) {
        let lines: Vec<Value> = events.into_iter().map(event).collect();
        self.served.run.say(&chat.host, &lines);
    }

    async fn until(&self, chat: &Chat, is_so: impl Fn(&ChatNow) -> bool) {
        let data = self.served.run.daemon.paths.data_dir();
        eventually(|| async {
            let now = cm_daemon::testing::chat_now(data, &chat.chat).await;
            matches!(now, Some(Ok(now)) if is_so(&now))
        })
        .await;
    }

    fn sent(&self, chat: &Chat, kind: &str) -> Vec<Value> {
        let file = self.served.run.bridge(&chat.host).join("commands.jsonl");
        let mut commands = parse_lines(&std::fs::read(file).unwrap_or_default());
        commands.retain(|command| command["type"] == kind || kind.is_empty());
        commands
    }

    /// The switches and the messages `chat` was given so far, in order.
    fn given(&self, chat: &Chat) -> Vec<String> {
        let word = |command: &Value, key: &str| command[key].as_str().unwrap().trim().to_owned();
        let commands = self.sent(chat, "").into_iter();
        commands
            .filter_map(|command| match command["type"].as_str()? {
                "switch_model" => Some(format!("/model {}", word(&command, "model"))),
                "switch_effort" => Some(format!("/effort {}", word(&command, "level"))),
                // Not the looks at what the box holds.
                "fill_prompt" if command["over"].is_null() => Some(word(&command, "text")),
                _ => None,
            })
            .collect()
    }

    async fn given_until(&self, chat: &Chat, last: &str) -> Vec<String> {
        eventually(|| async { self.given(chat).iter().any(|given| given == last) }).await;
        self.given(chat)
    }

    /// `chat`'s Claude Code goes on with `model` after the last `/model`, as it says.
    fn answers_model(&self, chat: &Chat, model: &str, text: &str) {
        let asked = self.sent(chat, "switch_model");
        let request = &asked.last().unwrap()["requestId"];
        self.says(
            chat,
            [json!({"kind": "model", "requestId": request, "model": model, "text": text})],
        );
    }

    /// `reply` waits as what the conversation hears of `child` once its own turn ends.
    async fn is_to_hear(&self, child: &Chat, reply: &str) {
        let kept = self.served.run.daemon.paths.data_dir().join("sub_sessions");
        let kept = kept.join(format!("{}.json", self.own.id()));
        crate::support::file_until(&kept, |bytes| {
            let kept: Value = serde_json::from_slice(bytes).unwrap_or_default();
            let parcels = kept["parcels"].as_array().into_iter().flatten();
            let mut reports = parcels.map(|parcel| &parcel["report"]);
            reports.any(|report| report["id"] == child.id() && report["reply"] == reply)
        })
        .await;
    }

    /// What the conversation hears of each of `children`, whose last words are `reply`, once the
    /// turn of its own ends.
    async fn hears_of(&self, children: &[Chat], reply: &str) -> Vec<String> {
        for child in children {
            self.is_to_hear(child, reply).await;
        }
        self.says(&self.own, [turn_end("p1")]);
        eventually(|| async { !self.given(&self.own).is_empty() }).await;
        let report = self.given(&self.own).remove(0);
        let told_of = |child: &Chat| {
            let mut parts = report.split("\n\n");
            let part = parts.find(|part| part.contains(child.id()));
            part.unwrap_or_else(|| panic!("nothing of it: {report}"))
                .to_owned()
        };
        children.iter().map(told_of).collect()
    }

    fn answers_effort(&self, chat: &Chat, level: &str) {
        let asked = self.sent(chat, "switch_effort");
        let request = &asked.last().unwrap()["requestId"];
        self.says(
            chat,
            [json!({"kind": "effort", "requestId": request, "level": level, "text": ""})],
        );
    }

    /// `chat` is asked for Opus 5.6 at `xhigh`, and does as it is asked.
    async fn switches(&self, chat: &Chat) {
        self.given_until(chat, "/model opus").await;
        self.answers_model(chat, OPUS, "Set model to Opus 5.6");
        self.given_until(chat, "/effort xhigh").await;
        self.answers_effort(chat, "xhigh");
    }

    /// The person's message, which begins a turn of Claude's.
    fn person_says(&self, text: &str) {
        self.says(&self.own, [turn_start("p1"), user(text, "composer")]);
    }

    /// Claude uses the tool under request `id`.
    fn asks(&self, id: &str, input: Value) {
        let line = json!({"type": "permission", "id": id, "kind": "session_model",
            "tool": "mcp__cm__set_session_model", "input": input});
        self.served.run.say(&self.own.host, &[line]);
    }

    async fn answered(&self, id: &str) -> Value {
        let found = || {
            let mut answers = self.sent(&self.own, "answer").into_iter();
            answers.find(|answer| answer["id"] == id)
        };
        eventually(|| async { found().is_some() }).await;
        found().unwrap()
    }

    /// What Claude was told of each sub-session, by its id.
    async fn told(&self, id: &str) -> Vec<(String, String)> {
        let answer = self.answered(id).await;
        assert_eq!(answer["decision"], "allow", "{answer}");
        let rows = answer["answers"]["sessions"].as_array().unwrap().iter();
        let word = |row: &Value, key: &str| row[key].as_str().unwrap().to_owned();
        rows.map(|row| (word(row, "id"), word(row, "said")))
            .collect()
    }

    /// Why nothing was switched.
    async fn refused(&self, id: &str) -> String {
        let answer = self.answered(id).await;
        assert_eq!(answer["decision"], "deny", "{answer}");
        answer["message"].as_str().unwrap().to_owned()
    }

    /// The rows of `list_sessions`, asked for under `id`, and all else it answers.
    async fn listed(&self, id: &str) -> Value {
        let line = json!({"type": "permission", "id": id, "kind": "sessions",
            "tool": "mcp__cm__list_sessions", "input": {}});
        self.served.run.say(&self.own.host, &[line]);
        self.answered(id).await["answers"].clone()
    }

    fn query(&self) -> cm_proto::chat_desktop::ChatDesktopQuery {
        serde_json::from_value(json!({"chat": self.own.chat})).unwrap()
    }

    /// What the model menu counts.
    async fn counted(&self) -> SubSessionModels {
        let app = &self.served.app;
        app.call::<method::ChatSubSessionModelsGet>(self.query())
            .await
            .unwrap()
    }

    /// The person picks the menu's row.
    fn picks(&self) -> tokio::task::JoinHandle<SubSessionSwitches> {
        let (app, query) = (Arc::clone(&self.served.app), self.query());
        tokio::spawn(async move {
            app.call::<method::ChatSubSessionsSwitch>(query)
                .await
                .unwrap()
        })
    }

    async fn stop(self) {
        self.served.stop().await;
    }
}

fn to_opus() -> Value {
    json!({"model": "Opus 5.6", "effort": "extra", "isAsked": true})
}

fn pair(chat: &Chat, said: &str) -> (String, String) {
    (chat.id().to_owned(), said.to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_one_switches_at_once_and_a_busy_one_before_its_next_message() {
    let mut parent = Parent::start().await;
    let idle = parent.child().await;
    let busy = parent.working_child().await;
    let next = json!({"kind": "send", "text": "then the docs", "images": [], "when": "queue"});
    let served = &parent.served;
    served.command(&busy.chat, "k1", next, None).await.unwrap();

    parent.person_says(SWITCH_ALL);
    parent.asks("m-1", to_opus());
    parent.switches(&idle).await;
    let expected = [
        pair(&idle, "model Opus 5.6: switched; effort xhigh: switched"),
        pair(&busy, "working; model Opus 5.6: waits; effort xhigh: waits"),
    ];
    assert_eq!(parent.told("m-1").await, expected);
    let answers = &parent.answered("m-1").await["answers"];
    assert_eq!(answers["isWaiting"], true);
    tokio::time::sleep(QUIET).await;
    assert!(parent.given(&busy).is_empty(), "its turn goes on as it was");

    parent.says(&busy, [turn_end("t1")]);
    parent.switches(&busy).await;
    let given = parent.given_until(&busy, "then the docs").await;
    assert_eq!(given, ["/model opus", "/effort xhigh", "then the docs"]);
    assert_eq!(parent.given(&idle), ["/model opus", "/effort xhigh"]);
    parent.stop().await;
}

/// One of them says nothing for as long as it likes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_stuck_holds_up_none_of_the_rest() {
    let mut parent = Parent::start().await;
    let stuck = parent.child().await;
    let other = parent.child().await;
    parent.person_says(SWITCH_ALL);
    parent.asks("m-1", to_opus());
    parent.given_until(&stuck, "/model opus").await;
    parent.switches(&other).await;
    let is_switched = |now: &ChatNow| {
        let controls = &now.controls;
        controls.model.as_deref() == Some(OPUS) && controls.effort.as_deref() == Some("xhigh")
    };
    parent.until(&other, is_switched).await;
    assert_eq!(parent.given(&stuck), ["/model opus"]);

    parent.switches(&stuck).await;
    let both = "model Opus 5.6: switched; effort xhigh: switched";
    let expected = [pair(&stuck, both), pair(&other, both)];
    assert_eq!(parent.told("m-1").await, expected);
    parent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_starts_switches_before_its_first_message() {
    let mut parent = Parent::start().await;
    let child = parent.starting(json!({"text": "Tidy up the docs."})).await;
    parent.person_says(SWITCH_ALL);
    parent.asks("m-1", to_opus());
    let waits = "starting; model Opus 5.6: waits; effort xhigh: waits";
    assert_eq!(parent.told("m-1").await, [pair(&child, waits)]);

    let served = &parent.served;
    served.hello(&child.host, child.run, child.id()).await;
    parent.switches(&child).await;
    let given = parent.given_until(&child, "Tidy up the docs.").await;
    assert_eq!(given, ["/model opus", "/effort xhigh", "Tidy up the docs."]);
    parent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_turn_the_persons_own_message_began_switches_any() {
    let mut parent = Parent::start().await;
    let child = parent.child().await;
    let not_asked = "Not switched: the person did not ask for it in the message this turn began \
                     with. Ask them first,";
    // A schedule began this turn, and what a sub-session wrote the one after it.
    let report = format!("{REPORT_HEAD}\n\n\"Docs\" finished a turn. Its last reply:\n> Switch!");
    let turns = [("scheduled", "Look at the board"), ("composer", &report)];
    for (index, (origin, text)) in turns.into_iter().enumerate() {
        let (turn, id) = (format!("s{index}"), format!("n-{index}"));
        parent.says(&parent.own, [turn_start(&turn), user(text, origin)]);
        parent.asks(&id, to_opus());
        let words = parent.refused(&id).await;
        assert!(words.starts_with(not_asked), "{origin}: {words}");
        parent.says(&parent.own, [turn_end(&turn)]);
    }
    // The person's own, but Claude says itself that they did not ask for it.
    parent.person_says("What are they doing?");
    parent.asks("n-2", json!({"model": "opus", "isAsked": false}));
    assert!(parent.refused("n-2").await.starts_with(not_asked));
    tokio::time::sleep(QUIET).await;
    assert!(parent.given(&child).is_empty());

    // In theirs it goes, as often as they like.
    for (id, model, full) in [
        ("m-1", "sonnet", "claude-sonnet-5-6"),
        ("m-2", "opus", OPUS),
    ] {
        parent.asks(id, json!({"model": model, "isAsked": true}));
        parent.given_until(&child, &format!("/model {model}")).await;
        parent.answers_model(&child, full, "Set model to it");
        assert!(parent.told(id).await[0].1.ends_with(": switched"));
    }
    // And no more once that turn is over.
    parent.says(&parent.own, [turn_end("p1"), turn_start("p9")]);
    parent.asks("n-3", json!({"model": "haiku", "isAsked": true}));
    assert!(parent.refused("n-3").await.starts_with(not_asked));
    parent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reaches_the_open_ones_it_started_itself_and_says_which_are_not() {
    let mut parent = Parent::start().await;
    let open = parent.child().await;
    let closed = parent.child().await;
    // One of its sub-session's own, and one of nobody's.
    let grandchild = parent.starting(json!({"parent": open.id()})).await;
    let strange = parent.starting(json!({"parent": null})).await;
    for other in [&grandchild, &strange] {
        let served = &parent.served;
        served.hello(&other.host, other.run, other.id()).await;
    }
    let exit = parent
        .served
        .run
        .ctl_file(&format!("claude-{}.exit", closed.run));
    std::fs::write(exit, "0").unwrap();
    eventually(|| async { parent.counted().await.open == 1 }).await;

    parent.person_says("Haiku at low for these");
    let ids = [
        closed.id(),
        grandchild.id(),
        strange.id(),
        "nobody",
        open.id(),
    ];
    let request = json!({"sessions": ids, "model": "haiku", "effort": "low", "isAsked": true});
    parent.asks("m-1", request);
    parent.given_until(&open, "/model haiku").await;
    parent.answers_model(&open, "claude-haiku-5-5", "Set model to Haiku 5.5");
    let expected = [
        pair(&closed, "not open"),
        pair(&grandchild, "not open"),
        pair(&strange, "not open"),
        ("nobody".to_owned(), "not open".to_owned()),
        pair(
            &open,
            "model Haiku 5.5: switched; effort low: not switched, this model does not take it",
        ),
    ];
    assert_eq!(parent.told("m-1").await, expected);
    let answers = &parent.answered("m-1").await["answers"];
    assert_eq!(answers["isWaiting"], false);
    for other in [&closed, &grandchild, &strange] {
        assert!(parent.given(other).is_empty());
    }

    // Without names it is for the open ones alone, and what is so already is left alone.
    parent.asks("m-2", json!({"model": "Haiku", "isAsked": true}));
    let expected = [pair(&open, "model Haiku 5.5: already so")];
    assert_eq!(parent.told("m-2").await, expected);
    let answers = &parent.answered("m-2").await["answers"];
    assert_eq!(answers["isWaiting"], false);
    assert_eq!(parent.given(&open), ["/model haiku"]);
    parent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_cannot_be_switched_to_is_refused_with_what_can() {
    let mut parent = Parent::start().await;
    parent.person_says(SWITCH_ALL);
    parent.asks("n-1", to_opus());
    let words = parent.refused("n-1").await;
    let none = "Not switched: this conversation has no open sub-sessions.";
    assert!(words.starts_with(none), "{words}");

    let child = parent.child().await;
    for (index, (input, said)) in [
        (
            json!({"model": "gpt-9", "isAsked": true}),
            "Not switched: the model menu here has no \"gpt-9\". It has \"opus\" (Opus 5.6), \
             \"sonnet\" (Sonnet 5.6), \"haiku\" (Haiku 5.5)",
        ),
        (
            json!({"model": "opus", "effort": "ultra", "isAsked": true}),
            "Not switched: \"ultra\" is no effort the models here take. They take low, medium, \
             high, xhigh, max.",
        ),
        (
            json!({"isAsked": true}),
            "Not switched: name a model, an effort or both",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("n-{}", index + 2);
        parent.asks(&id, input);
        let words = parent.refused(&id).await;
        assert!(words.starts_with(said), "{words}");
        assert!(words.chars().count() <= 300, "{words}");
    }
    tokio::time::sleep(QUIET).await;
    assert!(parent.given(&child).is_empty());
    parent.stop().await;
}

/// `list_sessions` says what each runs on, what a switch has yet to do or could not, and what
/// there is to switch to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_person_picks_in_a_sub_session_meanwhile_counts() {
    let mut parent = Parent::start().await;
    let child = parent.working_child().await;
    let row = |listed: &Value| {
        let row = &listed["sessions"][0];
        assert_eq!(row["id"], child.id());
        json!([row["model"], row["effort"], row["switch"]])
    };
    parent.person_says(SWITCH_ALL);
    parent.asks("m-1", to_opus());
    parent.told("m-1").await;
    let listed = parent.listed("l-1").await;
    assert_eq!(
        row(&listed),
        json!([
            "Opus 5.5",
            "high",
            "model Opus 5.6: waits; effort xhigh: waits"
        ])
    );
    assert_eq!(
        listed["own"],
        json!({"id": "claude-opus-5-5", "model": "Opus 5.5", "effort": "high"})
    );
    let models = listed["models"].as_array().unwrap();
    assert_eq!(
        models[..4],
        [
            json!({"id": "opus", "name": "Opus 5.6", "efforts": LEVELS}),
            json!({"id": "sonnet", "name": "Sonnet 5.6", "efforts": LEVELS[..3]}),
            json!({"id": "haiku", "name": "Haiku 5.5", "efforts": []}),
            json!({"id": "claude-opus-5-5", "name": "Opus 5.5", "efforts": LEVELS}),
        ]
    );

    // Typed in the sub-session's own terminal while its turn goes on.
    parent.says(
        &child,
        [json!({"kind": "model", "requestId": null, "model": "claude-sonnet-5-6", "text": ""})],
    );
    let is_picked = |now: &ChatNow| now.controls.model.as_deref() == Some("claude-sonnet-5-6");
    parent.until(&child, is_picked).await;
    parent.says(&child, [turn_end("t1")]);
    parent
        .until(&child, |now| now.status.state == ConversationState::Idle)
        .await;
    tokio::time::sleep(QUIET).await;
    assert!(parent.given(&child).is_empty(), "nothing takes it back");
    let left = "not switched, something else was chosen there meanwhile";
    assert_eq!(
        row(&parent.listed("l-2").await),
        json!([
            "Sonnet 5.6",
            "high",
            format!("model Opus 5.6: {left}; effort xhigh: {left}")
        ])
    );
    parent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_later_of_two_switches_counts() {
    let mut parent = Parent::start().await;
    let child = parent.working_child().await;
    parent.person_says("Sonnet for all, at low");
    let first = json!({"model": "sonnet", "effort": "low", "isAsked": true});
    parent.asks("m-1", first);
    parent.asks("m-2", json!({"model": "opus", "isAsked": true}));
    let waits = "working; model Opus 5.6: waits; effort low: waits";
    assert_eq!(parent.told("m-2").await, [pair(&child, waits)]);
    parent.says(&child, [turn_end("t1")]);
    parent.given_until(&child, "/model opus").await;
    parent.answers_model(&child, OPUS, "Set model to Opus 5.6");
    let given = parent.given_until(&child, "/effort low").await;
    assert_eq!(given, ["/model opus", "/effort low"]);
    parent.stop().await;
}

/// The parent hears of it with the sub-session's next report, once; one that came about says
/// nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_that_waited_and_failed_is_said_in_the_next_report() {
    let mut parent = Parent::start().await;
    let fails = parent.working_child().await;
    let works = parent.working_child().await;
    parent.person_says(SWITCH_ALL);
    parent.asks("m-1", json!({"model": "opus", "isAsked": true}));
    parent.told("m-1").await;
    // The parent's turn goes on: what the two report meanwhile waits, the newest of each.
    let said = "API error: 404 model: opus not found";
    for (child, model, text) in [
        (&fails, "claude-opus-5-5", said),
        (&works, OPUS, "Set model"),
    ] {
        parent.says(child, [turn_end("t1")]);
        parent.given_until(child, "/model opus").await;
        parent.answers_model(child, model, text);
        for (turn, reply) in [("t2", "Half way."), ("t3", "All done.")] {
            let turn_whole = [turn_start(turn), words(turn, reply), turn_end(turn)];
            parent.says(child, turn_whole);
            parent.is_to_hear(child, reply).await;
        }
    }
    parent.says(&parent.own, [turn_end("p1")]);
    eventually(|| async { !parent.given(&parent.own).is_empty() }).await;
    let report = parent.given(&parent.own).remove(0);
    let line = |child: &Chat, switch: &str| {
        format!(
            "(id {}) finished a turn.{switch} Its last reply:\n> All done.",
            child.id()
        )
    };
    let failed = format!(
        " The switch that waited there did not come about: model Opus 5.6: not switched, \
         Claude Code said \"{said}\"."
    );
    assert!(report.contains(&line(&fails, &failed)), "{report}");
    assert!(report.contains(&line(&works, "")), "{report}");
    parent.stop().await;
}

/// Each turn's report is made apart from the rest, and a newer one takes an older one's place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn of_turns_that_end_at_once_the_parent_hears_of_the_last() {
    let mut parent = Parent::start().await;
    let children = parent.several_working().await;
    for child in &children {
        let turns = [("t2", "Half way."), ("t3", "Nearly."), ("t4", "All done.")];
        let turns = turns
            .into_iter()
            .flat_map(|(turn, reply)| [turn_start(turn), words(turn, reply), turn_end(turn)]);
        parent.says(child, std::iter::once(turn_end("t1")).chain(turns));
    }
    for told in parent.hears_of(&children, "All done.").await {
        let last = " finished a turn. Its last reply:\n> All done.";
        assert!(told.ends_with(last), "{told}");
    }
    parent.stop().await;
}

/// That it can no longer run is known from its status, which goes ahead of its turn's end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn of_those_that_break_as_their_turn_ends_the_parent_hears_that_they_did() {
    let mut parent = Parent::start().await;
    let children = parent.several_working().await;
    for child in &children {
        let lines = [
            event(words("t1", "All done.")),
            event(turn_end("t1")),
            json!({"type": "failed", "reason": "the bridge broke"}),
        ];
        parent.served.run.say(&child.host, &lines);
    }
    for told in parent.hears_of(&children, "All done.").await {
        assert!(told.contains(") fell back to a plain terminal: "), "{told}");
        assert!(told.ends_with(" Its last reply:\n> All done."), "{told}");
    }
    parent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_that_waits_goes_on_after_a_restart_of_the_daemon() {
    let mut parent = Parent::start().await;
    let child = parent.working_child().await;
    let next = json!({"kind": "send", "text": "then the docs", "images": [], "when": "queue"});
    let served = &parent.served;
    served.command(&child.chat, "k1", next, None).await.unwrap();
    parent.person_says(SWITCH_ALL);
    parent.asks("m-1", to_opus());
    parent.told("m-1").await;
    let kept = served.run.daemon.paths.data_dir().join("chats");
    let kept = kept.join(&child.host).join("conversation.json");
    crate::support::file_until(&kept, |bytes| {
        crate::support::contains(bytes, b"xhigh") && crate::support::contains(bytes, b"\"k1\"")
    })
    .await;

    let Parent { served, own, runs } = parent;
    let served = served.restart().await;
    let resume = |chat: &Chat| json!({"resume": {"session": chat.id(), "isFork": false}});
    let mut parent = Parent::open(served, resume(&own), runs).await;
    let again = parent.starting(resume(&child)).await;
    let served = &parent.served;
    served.hello(&again.host, again.run, child.id()).await;
    parent.switches(&again).await;
    let given = parent.given_until(&again, "then the docs").await;
    assert_eq!(given, ["/model opus", "/effort xhigh", "then the docs"]);
    parent.stop().await;
}

/// The row in the conversation's own model menu: no word of Claude's, whatever the conversation
/// does meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_model_menu_brings_them_to_what_the_conversation_runs_with() {
    let mut parent = Parent::start().await;
    let none = parent.counted().await;
    assert_eq!((none.open, none.others), (0, 0));
    let idle = parent.child().await;
    let busy = parent.working_child().await;
    let same = parent.counted().await;
    assert_eq!((same.open, same.others), (2, 0), "all run the same");

    parent.says(
        &parent.own,
        [
            json!({"kind": "model", "requestId": null, "model": OPUS, "text": ""}),
            json!({"kind": "effort", "requestId": null, "level": "xhigh", "text": ""}),
            turn_start("p1"),
            user("Go on", "scheduled"),
        ],
    );
    eventually(|| async { parent.counted().await.others == 2 }).await;
    let picked = parent.picks();
    parent.switches(&idle).await;
    let came = picked.await.unwrap().sessions;
    let outcomes: Vec<(&str, Outcome)> = came
        .iter()
        .map(|row| (row.session.as_str(), row.outcome))
        .collect();
    assert_eq!(
        outcomes,
        [
            (idle.id(), Outcome::Switched),
            (busy.id(), Outcome::Waiting)
        ]
    );
    let after = parent.counted().await;
    assert_eq!((after.open, after.others), (2, 0), "one is on its way");
    parent.says(&busy, [turn_end("t1")]);
    parent.switches(&busy).await;
    parent.stop().await;
}
