//! A project only pinned conversations, or conversations under another project's, are in: the
//! computer's sidebar lists it in no section but names it beside the pinned row, so a phone gets
//! it with no conversations of its own, out of the order, and is told when it comes and goes.

use std::time::Duration;

use cm_proto::ConversationLabel;
use cm_remote::api::list_rules::project_key;
use serde_json::{Value, json};

use super::api::{Api, connected};
use super::list::{chat, session};
use crate::remote::list::build::project_id;
use crate::remote::testing::chats::account;
use crate::remote::testing::lists::{conversation, parts, projects_of};

const SIDE_TOOL: &str = "/Users/someone/Side/tool";
const WORK_TOOL: &str = "/Users/someone/Work/tool";
const LIB: &str = "/Users/someone/Other/lib";
const APP: &str = "/Users/someone/Work/app";

fn id(path: &str) -> String {
    project_id(&project_key(path))
}

/// Side/tool holds only a pinned conversation, and Other/lib only one under it; Work/tool and
/// Work/app hold one each.
fn fill(api: &Api) {
    let mut list = parts(account());
    let mut under = conversation(&session(11), LIB, 40);
    under.parent = Some(session(10));
    list.index.conversations = vec![
        under,
        conversation(&session(13), WORK_TOOL, 30),
        conversation(&session(10), SIDE_TOOL, 20),
        conversation(&session(12), APP, 10),
    ];
    list.index.projects = projects_of(&list.index.conversations);
    list.labels = vec![ConversationLabel {
        session: session(10),
        title: None,
        pinned: true,
    }];
    api.lists.set(account(), list);
}

fn projects(page: &Value) -> Vec<(String, String, Option<String>, u64)> {
    page["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|project| {
            (
                project["id"].as_str().unwrap().to_owned(),
                project["name"].as_str().unwrap().to_owned(),
                project["hint"].as_str().map(str::to_owned),
                project["conversations"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn every_rows_project_is_named_and_those_only_pinned_rows_are_in_stand_apart() {
    let mut api = connected().await;
    fill(&api);
    let page = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    let listed = projects(&page);
    // The sidebar's 專案 first, named as it names them; then those only pinned rows are in.
    assert_eq!(
        listed,
        [
            (id(WORK_TOOL), "tool".to_owned(), None, 1),
            (id(APP), "app".to_owned(), None, 1),
            (id(LIB), "lib".to_owned(), None, 0),
            (id(SIDE_TOOL), "tool".to_owned(), Some("Side".to_owned()), 0),
        ]
    );
    for row in page["rows"].as_array().unwrap() {
        assert!(
            listed.iter().any(|(id, ..)| row["project"] == id.as_str()),
            "{row}"
        );
    }
    let path = api
        .call(
            "list.path",
            json!({"account": account(), "project": id(SIDE_TOOL)}),
        )
        .await
        .unwrap();
    assert_eq!(path["path"], "~/Side/tool");

    // Arranging moves the listed ones alone; the others stay out of the order.
    api.call(
        "list.moveProject",
        json!({"account": account(), "project": id(APP), "direction": "up"}),
    )
    .await
    .unwrap();
    api.call(
        "list.moveProject",
        json!({"account": account(), "project": id(SIDE_TOOL), "direction": "up"}),
    )
    .await
    .unwrap();
    assert_eq!(
        api.lists.calls(),
        [format!("arrange [\"{APP}\", \"{WORK_TOOL}\"]")]
    );
}

async fn changes(api: &mut Api) -> Vec<Value> {
    let mut said = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_millis(2500);
    loop {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return said;
        }
        match tokio::time::timeout(left, api.next_event()).await {
            Ok((_, body)) => said.extend(body["changes"].as_array().cloned().unwrap_or_default()),
            Err(_) => return said,
        }
    }
}

fn of_kind<'a>(changes: &'a [Value], kind: &str) -> Vec<&'a Value> {
    changes
        .iter()
        .filter(|change| change["kind"] == kind)
        .collect()
}

#[tokio::test(start_paused = true)]
async fn pinning_a_projects_last_conversation_keeps_it_named_and_takes_it_out_of_the_order() {
    let mut api = connected().await;
    fill(&api);
    api.call("list.watch", json!({"account": account()}))
        .await
        .unwrap();
    api.call("list.get", json!({"account": account()}))
        .await
        .unwrap();

    api.call("list.pin", json!({"chat": chat(12), "pinned": true}))
        .await
        .unwrap();
    let said = changes(&mut api).await;
    assert!(of_kind(&said, "projectRemoved").is_empty(), "{said:?}");
    let project = of_kind(&said, "project");
    assert_eq!(project.len(), 1, "{said:?}");
    assert_eq!(project[0]["project"]["id"], id(APP));
    assert_eq!(project[0]["project"]["conversations"], 0);
    assert_eq!(
        of_kind(&said, "order")[0]["projects"],
        json!([id(WORK_TOOL)])
    );
    let pinned = of_kind(&said, "row");
    assert_eq!(pinned[0]["row"]["project"], id(APP));
    assert_eq!(pinned[0]["row"]["pin"], 1);

    api.call("list.pin", json!({"chat": chat(12), "pinned": false}))
        .await
        .unwrap();
    let said = changes(&mut api).await;
    assert_eq!(of_kind(&said, "project")[0]["project"]["conversations"], 1);
    assert_eq!(
        of_kind(&said, "order")[0]["projects"],
        json!([id(WORK_TOOL), id(APP)])
    );

    // Once no row is in it, it goes.
    api.lists.change(account(), |parts| {
        parts
            .index
            .conversations
            .retain(|one| one.session != session(10));
    });
    let said = changes(&mut api).await;
    let gone: Vec<&Value> = of_kind(&said, "projectRemoved");
    assert_eq!(gone.len(), 1, "{said:?}");
    assert_eq!(gone[0]["project"], id(SIDE_TOOL));
    // Lib's row came to the top: lib is listed now, where the computer's order puts it.
    let lib = of_kind(&said, "project");
    assert_eq!(lib[0]["project"]["id"], id(LIB));
    assert_eq!(lib[0]["project"]["conversations"], 1);
    assert_eq!(
        of_kind(&said, "order")[0]["projects"],
        json!([id(LIB), id(WORK_TOOL), id(APP)])
    );
}
