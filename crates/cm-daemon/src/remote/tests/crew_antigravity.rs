//! An account's Antigravity in 協作 and the phone apps that are out: each reads the goals and the
//! tasks it works on as any other, with its name on them, and not whose agent it is.
#![cfg(unix)]

use cm_proto::{Event, TeamMemberRef};
use cm_remote::api::ApiError;
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::antigravity::APPS;
use super::api::{chat_json, command};
use super::codex::unsupported;
use super::crew2::{heard, phone};
use crate::crew::tests::fixture;
use crate::remote::crew::view;
use crate::remote::testing::chats::{chat, live};
use crate::remote::testing::crew as sample;

/// `value` with the account's Antigravity at work wherever the sample has its Claude.
fn by_antigravity<T: Serialize + DeserializeOwned>(value: &T) -> T {
    let text = serde_json::to_string(value).expect("JSON");
    let claude = format!(r#""worker":{{"account":"{}"}}"#, sample::ACCOUNT);
    assert!(text.contains(&claude), "{text}");
    let antigravity = claude.replace("account", "antigravity");
    serde_json::from_str(&text.replace(&claude, &antigravity)).expect("as the crew has it")
}

#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_reads_what_a_member_of_antigravitys_does() {
    let fixture = fixture().await;
    for app in &APPS {
        let (told, mut api) = phone(&fixture, app.features).await;
        api.call("crew.watch", json!({})).await.unwrap();
        let claude = sample::worker("ready");
        let mut antigravity = claude.clone();
        antigravity.worker = TeamMemberRef::Antigravity(claude.worker.account().unwrap());
        for event in [
            Event::CrewWorkers(vec![claude, antigravity]),
            Event::CrewProject(Box::new(by_antigravity(&sample::project()))),
            Event::CrewGoal(Box::new(by_antigravity(&sample::goal("o1a2b3")))),
            Event::CrewTask(Box::new(by_antigravity(&sample::task(
                "t1a2b3", "working", "member",
            )))),
        ] {
            told.events.send(event).ok();
        }
        let changes: Vec<Value> = heard(&mut api)
            .await
            .into_iter()
            .flat_map(|body| match body["changes"].as_array() {
                Some(changes) => changes.clone(),
                None => vec![body],
            })
            .collect();
        let said = json!(changes).to_string();
        assert!(!said.contains("ntigravity"), "{}: {said}", app.version);
        let of = |kind: &str| -> Vec<&Value> {
            let changes = changes.iter().filter(|change| change["kind"] == kind);
            changes.map(|change| &change[kind]).collect()
        };
        let workers = of("worker");
        let [worker] = &workers[..] else {
            panic!("{}: {said}", app.version);
        };
        assert_eq!(worker["kind"], "account", "its Claude alone is listed");

        let (projects, goals, tasks) = (of("project"), of("goal"), of("task"));
        let ([project], [goal], [task]) = (&projects[..], &goals[..], &tasks[..]) else {
            panic!("{}: {said}", app.version);
        };
        let member = &project["members"][0];
        let somebody = |worker: &Value, name: &Value| {
            assert_eq!((worker, name), (&json!("unknown"), &json!("Work")));
        };
        somebody(&member["worker"], &member["workerName"]);
        somebody(&goal["lead"]["worker"], &goal["lead"]["name"]);
        somebody(&task["worker"], &task["workerName"]);
        assert_eq!(
            (&goal["id"], &goal["state"]),
            (&json!("o1a2b3"), &json!("waiting"))
        );
        assert_eq!(
            (&task["id"], &task["state"]),
            (&json!("t1a2b3"), &json!("working"))
        );
        for (thing, field) in [(goal, "title"), (task, "title"), (task, "summary")] {
            let words = thing[field].as_str().unwrap_or_default();
            assert!(!words.is_empty(), "{}: {field} of {thing}", app.version);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_makes_no_member_or_lead_of_antigravity() {
    let fixture = fixture().await;
    let boss = view::account(fixture.account());
    let folder = view::folder::id_of(&fixture.root.join("repo").display().to_string());
    let no: Result<Value, ApiError> = unsupported("antigravity");
    for app in &APPS {
        let (_told, mut api) = phone(&fixture, app.features).await;
        let lead = json!({
            "key": "k-1", "name": "New", "folders": [folder], "lead": boss,
            "leadProvider": "antigravity",
        });
        assert_eq!(
            api.call("crew.createProject", lead).await,
            no,
            "{}",
            app.version
        );
        let worker = json!({ "antigravity": boss });
        let member = json!({ "name": "One", "worker": worker, "isLead": false, "seats": 1 });
        let add = json!({ "key": "k-2", "project": fixture.project, "member": member });
        assert_eq!(api.call("crew.addMember", add).await, no, "{}", app.version);
    }
}

/// 協作 says to every phone that its members may be of other providers: its conversations are
/// written to as before.
#[tokio::test(start_paused = true)]
async fn an_app_that_is_out_writes_to_a_crews_antigravity_as_to_its_codex() {
    let fixture = fixture().await;
    for app in &APPS {
        let (_told, mut api) = phone(&fixture, app.features).await;
        let mut state = live(cm_chat_proto::PermissionModeId::Default);
        state.provider = cm_model::Provider::Antigravity;
        api.chats.set(chat(), state);
        api.chats.give_to_crew(chat());
        let said = command("k1", json!({"kind": "send", "text": "go on"}));
        api.call("chat.command", said).await.unwrap();
        assert_eq!(api.chats.commands().len(), 1, "{}", app.version);
        let open = api.call("chat.open", json!({"chat": chat_json()})).await;
        assert!(open.is_ok(), "{}: {open:?}", app.version);
    }
}
