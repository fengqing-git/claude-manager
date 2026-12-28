//! An account's list through a real session: what it holds and never holds, its pages within
//! 256 KiB, more of a project, the path to copy, and its stream merged at most once a second.
//! What a phone changes in it is in `list_changes.rs`.

use std::collections::HashSet;
use std::time::Duration;

use cm_chat_proto::desktop::DesktopRunningTask;
use cm_chat_proto::{ChatNeed, ConversationState};
use cm_remote::api::{ApiError, Missing, limits};
use serde_json::{Value, json};

use super::api::{Api, connected};
use crate::remote::testing::chats::{account, entry};
use crate::remote::testing::lists::{HOME, conversation, parts, projects_of};

pub(super) const WORK_APP: &str = "/Users/someone/Work/app";
pub(super) const HOME_APP: &str = "/Users/someone/Personal/app";
const OWN: &str = "/Users/someone/Claude Manager/Work";

pub(super) fn session(number: u32) -> String {
    format!("00000000-0000-4000-8000-{number:012x}")
}

pub(super) fn chat(number: u32) -> Value {
    json!({"instance": account(), "session": session(number)})
}

fn task(id: &str, parent: Option<&str>, started: i64) -> DesktopRunningTask {
    serde_json::from_value(json!({
        "id": id, "kind": "agent", "title": format!("look {id}"), "detail": "Explore",
        "cliId": id, "parent": parent,
        "startedAt": jiff::Timestamp::from_second(1_800_000_000 + started).unwrap(),
        "latestStep": {"id": "s", "tool": "Grep", "state": "running", "output": "secret output",
            "input": {"pattern": "password"}, "startedAt": "2027-01-15T08:00:00Z"},
    }))
    .unwrap()
}

/// Two projects of one name, the account's own folder, a pinned conversation, a sub-session, one
/// that ran in the background, one a phone runs that waits on the person with seven subagents.
/// By activity: Personal/app, the account's own, Work/app.
pub(super) fn fill(api: &Api) {
    let mut list = parts(account());
    let mut sub = conversation(&session(3), WORK_APP, 30);
    sub.parent = Some(session(1));
    let mut background = conversation(&session(5), HOME_APP, 50);
    background.is_headless = true;
    let mut renamed = conversation(&session(2), HOME_APP, 20);
    renamed.title = Some("Claude's name".to_owned());
    list.index.conversations = vec![
        background,
        conversation(&session(4), OWN, 40),
        sub,
        renamed,
        conversation(&session(6), HOME_APP, 15),
        conversation(&session(1), WORK_APP, 10),
        conversation(&session(7), WORK_APP, 5),
    ];
    list.index.projects = projects_of(&list.index.conversations);
    list.labels = vec![cm_proto::ConversationLabel {
        session: session(2),
        title: Some("My own".to_owned()),
        pinned: true,
    }];
    list.workspaces = vec![OWN.to_owned()];
    let mut live = entry(ConversationState::NeedsApproval, false);
    live.chat = serde_json::from_value(chat(1)).unwrap();
    list.live = vec![live];
    list.from_phone = HashSet::from([session(1)]);
    let mut tasks = vec![task("a", None, 1), task("a1", Some("a"), 2)];
    tasks.extend((0..5).map(|number| task(&format!("t{number}"), None, 3 + number)));
    list.tasks.insert(session(1), tasks);
    api.lists.set(account(), list);
}

pub(super) fn rows(page: &Value) -> Vec<&Value> {
    page["rows"]
        .as_array()
        .map(|rows| rows.iter().collect())
        .unwrap_or_default()
}

pub(super) fn row(page: &Value, number: u32) -> &Value {
    rows(page)
        .into_iter()
        .find(|row| row["chat"]["session"] == session(number))
        .unwrap_or_else(|| panic!("{number} is not in {page}"))
}

#[tokio::test(start_paused = true)]
async fn the_list_is_the_computers_with_no_path_in_it() {
    let mut api = connected().await;
    fill(&api);
    let page = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    assert!(page.get("next").is_none());
    assert_eq!(page["summary"]["hiddenBackground"], 1);
    assert_eq!(page["summary"]["source"], "live");
    let projects = page["projects"].as_array().unwrap();
    let names: Vec<(&str, Option<&str>)> = projects
        .iter()
        .map(|project| (project["name"].as_str().unwrap(), project["hint"].as_str()))
        .collect();
    // The pinned one left its project, and the background one is hidden.
    assert_eq!(
        names,
        [
            ("app", Some("Personal")),
            ("Work", None),
            ("app", Some("Work"))
        ]
    );
    assert_eq!(projects[1]["isThisComputer"], true);
    assert_eq!(projects[2]["conversations"], 2);
    assert_eq!(
        projects[0]["conversations"], 1,
        "the pinned one is not counted"
    );

    let pinned = row(&page, 2);
    assert_eq!(
        (&pinned["title"], &pinned["pin"]),
        (&json!("My own"), &json!(0))
    );
    assert_eq!(pinned["titleFrom"], "custom");
    assert_eq!(pinned["automatic"], "Claude's name");
    assert_eq!(
        rows(&page)[0]["chat"]["session"],
        session(2),
        "the pinned lead"
    );
    let waiting = row(&page, 1);
    assert_eq!(waiting["state"], "needsApproval");
    assert_eq!(waiting["origin"], json!({"kind": "phone"}));
    assert_eq!(waiting["tasks"].as_array().unwrap().len(), 6);
    assert_eq!(waiting["moreTasks"], 1);
    assert_eq!(waiting["tasks"][1]["under"], "a");
    assert_eq!(waiting["tasks"][0]["tool"], "Grep");
    assert_eq!(waiting["titleFrom"], "said");
    assert!(
        waiting.get("said").is_none(),
        "the title is the first message"
    );
    assert_eq!(row(&page, 3)["parent"], session(1));
    assert_eq!(row(&page, 4)["titleFrom"], "said");
    assert_eq!(row(&page, 4)["state"], "finished");

    let written = page.to_string();
    for secret in [
        "/Users/",
        "secret output",
        "password",
        "Claude Manager/Work",
    ] {
        assert!(!written.contains(secret), "{secret} in {written}");
    }

    let with_background = api
        .call(
            "list.get",
            json!({"account": account(), "background": true}),
        )
        .await
        .unwrap();
    assert_eq!(row(&with_background, 5)["isBackground"], true);
    assert_eq!(with_background["summary"]["hiddenBackground"], 0);

    let project = projects[2]["id"].as_str().unwrap();
    let path = api
        .call(
            "list.path",
            json!({"account": account(), "project": project}),
        )
        .await
        .unwrap();
    assert_eq!(path["path"], "~/Work/app");
    let path = api
        .call(
            "list.path",
            json!({"account": account(), "session": session(3)}),
        )
        .await
        .unwrap();
    assert_eq!(path["path"], "~/Work/app");
    let missing = api
        .call(
            "list.path",
            json!({"account": account(), "project": "j0123456789abcdef01234567"}),
        )
        .await;
    assert_eq!(
        missing,
        Err(ApiError::NotFound {
            what: Missing::Project
        })
    );
    assert!(HOME.starts_with("/Users/"));
}

/// Five thousand conversations of fifty projects, with the longest titles of any script.
fn crowd(api: &Api) {
    let mut list = parts(account());
    let long = "長".repeat(limits::MAX_CONVERSATION_TITLE_CHARS);
    list.index.conversations = (0..5000u32)
        .map(|number| {
            let mut one = conversation(
                &session(number),
                &format!("/Users/someone/p{}", number % 50),
                i64::from(5000 - number),
            );
            one.title = Some(long.clone());
            one.prompt = Some("說".repeat(200));
            if number % 7 == 6 {
                one.parent = Some(session(number - 1));
            }
            one
        })
        .collect();
    list.index.projects = projects_of(&list.index.conversations);
    api.lists.set(account(), list);
}

#[tokio::test(start_paused = true)]
async fn five_thousand_conversations_come_in_pages_within_256_kib() {
    let mut api = connected().await;
    crowd(&api);
    let mut page = api
        .call(
            "list.get",
            json!({"account": account(), "rows": limits::MAX_LIST_ROWS}),
        )
        .await
        .unwrap();
    let mut seen = HashSet::new();
    let mut projects = 0;
    let mut pages = 0;
    loop {
        pages += 1;
        assert!(page.to_string().len() <= limits::MAX_BODY_BYTES);
        projects += page["projects"].as_array().map_or(0, Vec::len);
        for row in rows(&page) {
            assert!(seen.insert(row["chat"]["session"].as_str().unwrap().to_owned()));
        }
        let Some(next) = page["next"].as_str().map(str::to_owned) else {
            break;
        };
        page = api
            .call(
                "list.get",
                json!({"account": account(), "rows": limits::MAX_LIST_ROWS, "after": next}),
            )
            .await
            .unwrap();
    }
    assert_eq!((seen.len(), projects), (5000, 50));
    let children = (0..5000u32).filter(|number| number % 7 == 6).count();
    assert!(children > 700);
    assert!(pages > 5, "{pages} pages");
    let stale = api
        .call("list.get", json!({"account": account(), "after": "l1-1"}))
        .await;
    assert_eq!(
        stale,
        Err(ApiError::Invalid {
            field: "after".to_owned()
        })
    );

    // The first pages give each project eight top-level ones, `list.rows` the rest.
    let first = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    let project = first["projects"][0]["id"].as_str().unwrap().to_owned();
    let count = first["projects"][0]["conversations"].as_u64().unwrap();
    let top = |rows: Vec<&Value>| {
        rows.into_iter()
            .filter(|row| row["project"] == project.as_str() && row.get("parent").is_none())
            .count()
    };
    let mut roots = top(rows(&first));
    assert_eq!(roots, 8);
    let mut offset = 8;
    loop {
        let answer = api
            .call(
                "list.rows",
                json!({"account": account(), "project": project, "offset": offset,
                       "limit": limits::MAX_LIST_ROWS_PAGE}),
            )
            .await
            .unwrap();
        assert!(answer.to_string().len() <= limits::MAX_BODY_BYTES);
        roots += top(rows(&answer));
        match answer["next"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(
        roots as u64, count,
        "every top-level conversation of the project"
    );
}

async fn list_events(api: &mut Api, wait: Duration) -> Vec<Value> {
    let mut events = Vec::new();
    let until = tokio::time::Instant::now() + wait;
    loop {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return events;
        }
        match tokio::time::timeout(left, api.next_event()).await {
            Ok((_, body)) if body.get("changes").is_some() => events.push(body),
            Ok(_) => {}
            Err(_) => return events,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn changes_are_told_merged_at_most_once_a_second() {
    let mut api = connected().await;
    fill(&api);
    api.call("list.watch", json!({"account": account()}))
        .await
        .unwrap();
    let first = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    let revision = first["revision"].as_u64().unwrap();
    // The computer's own sidebar renames one twice and moves another on.
    for title in ["One", "Two"] {
        api.lists.change(account(), |parts| {
            parts.labels[0].title = Some(title.to_owned());
        });
    }
    api.lists.change(account(), |parts| {
        parts
            .index
            .conversations
            .retain(|one| one.session != session(4));
    });
    let events = list_events(&mut api, Duration::from_millis(2500)).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let changes = events[0]["changes"].as_array().unwrap();
    assert!(events[0]["revision"].as_u64().unwrap() > revision);
    let kinds: Vec<&str> = changes
        .iter()
        .map(|change| change["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"row")
            && kinds.contains(&"rowRemoved")
            && kinds.contains(&"projectRemoved"),
        "{kinds:?}"
    );
    let renamed = changes
        .iter()
        .find(|change| change["kind"] == "row")
        .unwrap();
    assert_eq!(renamed["row"]["title"], "Two");
    assert!(renamed["row"]["rev"].as_u64().unwrap() > revision);

    // Nothing more while nothing changes; the projects' new order once it does.
    assert!(
        list_events(&mut api, Duration::from_secs(3))
            .await
            .is_empty()
    );
    api.lists
        .change(account(), |parts| parts.index.projects.reverse());
    let events = list_events(&mut api, Duration::from_millis(2500)).await;
    assert_eq!(events[0]["changes"][0]["kind"], "order");

    // Another account's, or the list with the background ones, is not this one.
    api.call("list.unwatch", json!({})).await.unwrap();
    api.lists.change(account(), |parts| parts.labels.clear());
    assert!(
        list_events(&mut api, Duration::from_secs(3))
            .await
            .is_empty()
    );
}

/// A row that waits on the person says who asks, the conversation's agent or Claude Manager
/// itself; one that changes in nothing else goes out again.
#[tokio::test(start_paused = true)]
async fn a_row_that_waits_says_who_asks() {
    use cm_model::Provider::{Claude, Codex};

    let mut api = connected().await;
    let question = Some(ChatNeed::Questions { count: 1 });
    let mut list = parts(account());
    let waiting = [
        (1, Claude, &question),
        (2, Codex, &question),
        (3, Claude, &question),
        (4, Codex, &question),
        (5, Claude, &None),
    ];
    for (number, provider, need) in waiting {
        let mut one = conversation(&session(number), WORK_APP, i64::from(number));
        one.provider = provider;
        list.index.conversations.push(one);
        let mut live = entry(ConversationState::NeedsAnswer, false);
        live.chat = serde_json::from_value(chat(number)).unwrap();
        live.provider = cm_proto::provider::wire(provider);
        live.need = need.clone();
        list.live.push(live);
    }
    list.index.projects = projects_of(&list.index.conversations);
    list.asked_by_us = [3, 4, 5].map(session).into_iter().collect();
    api.lists.set(account(), list);

    api.call("list.watch", json!({"account": account()}))
        .await
        .unwrap();
    let page = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    let asked: Vec<Option<&str>> = (1..=5)
        .map(|number| row(&page, number)["askedBy"].as_str())
        .collect();
    let us = Some("claudeManager");
    assert_eq!(asked, [Some("claude"), Some("codex"), us, us, None]);
    assert!(
        row(&page, 5).get("askedBy").is_none(),
        "nothing is asked there"
    );

    // The cards are answered as the agents ask as much.
    api.lists
        .change(account(), |parts| parts.asked_by_us.clear());
    let events = list_events(&mut api, Duration::from_millis(2500)).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let told: HashSet<(&str, &str)> = events[0]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| {
            let row = &change["row"];
            let session = row["chat"]["session"].as_str().unwrap();
            (session, row["askedBy"].as_str().unwrap())
        })
        .collect();
    let (third, fourth) = (session(3), session(4));
    assert_eq!(
        told,
        HashSet::from([(third.as_str(), "claude"), (fourth.as_str(), "codex")])
    );
}

#[tokio::test(start_paused = true)]
async fn too_much_at_once_says_reload() {
    let mut api = connected().await;
    crowd(&api);
    api.call("list.watch", json!({"account": account()}))
        .await
        .unwrap();
    api.call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    api.lists.change(account(), |parts| {
        for one in &mut parts.index.conversations {
            one.title = Some("changed".to_owned());
        }
    });
    let events = list_events(&mut api, Duration::from_millis(2500)).await;
    assert_eq!(events[0]["changes"], json!([{"kind": "reload"}]));
}
