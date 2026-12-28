//! The list a phone reads is the one the computer's sidebar shows: every case of
//! `sidebar_cases.json`, whose answers the app's own rules wrote (`sidebarParity.test.ts`), built
//! here with the daemon's.

use std::collections::{BTreeMap, HashMap, HashSet};

use cm_chat_proto::InstanceId;
use cm_chat_proto::desktop::DesktopRunningTask;
use cm_proto::{
    ConversationIndex, ConversationIndexSource, ConversationLabel, IndexedConversation,
    IndexedProject,
};
use cm_remote::api::list_rules::TitleWords;
use serde::Deserialize;
use serde_json::{Value, json};

use super::ListParts;
use super::build::{Asked, Built, build};

const CASES: &str = include_str!("sidebar_cases.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Words {
    pasted: String,
    this_computer: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    show_background: bool,
    projects: Vec<IndexedProject>,
    conversations: Vec<IndexedConversation>,
    labels: Vec<ConversationLabel>,
    workspaces: Vec<String>,
    tasks: HashMap<String, Vec<DesktopRunningTask>>,
    expected: Value,
}

#[derive(Deserialize)]
struct Cases {
    words: Words,
    cases: Vec<Case>,
}

fn account() -> InstanceId {
    "0194e3a0-0000-7000-8000-000000000001"
        .parse()
        .expect("an id")
}

fn parts_of(case: &Case) -> ListParts {
    ListParts {
        index: ConversationIndex {
            instance: cm_model::InstanceId::from(account().as_uuid()),
            source: ConversationIndexSource::Live,
            projects: case.projects.clone(),
            conversations: case.conversations.clone(),
            is_arranged: false,
            is_partial: false,
            read_at: jiff::Timestamp::UNIX_EPOCH,
        },
        labels: case.labels.clone(),
        live: Vec::new(),
        asked_by_us: HashSet::new(),
        from_phone: HashSet::new(),
        tasks: case.tasks.clone(),
        workspaces: case.workspaces.clone(),
        fresh: HashSet::new(),
    }
}

/// What the case's answers say, read off what the daemon built.
fn answers(built: &Built) -> Value {
    let session = |row: usize| built.rows[row].chat.session.clone();
    // The sidebar's 專案: the projects only pinned rows are in name those rows alone.
    let projects: Vec<Value> = built
        .listed()
        .map(|project| {
            let roots: Vec<String> = built.roots[&project.id]
                .iter()
                .map(|row| session(*row))
                .collect();
            json!({
                "path": built.project_paths[&project.id],
                "name": project.name,
                "hint": project.hint,
                "isThisComputer": project.is_this_computer,
                "isLinuxOnly": project.is_linux_only,
                "roots": roots,
            })
        })
        .collect();
    let mut children = BTreeMap::new();
    let mut titles = BTreeMap::new();
    for (at, row) in built.rows.iter().enumerate() {
        let holder = &row.chat.session;
        let task_key = |id: &str| format!("chatTask:{holder}:{id}");
        let mut under: Vec<String> = built.children[at]
            .iter()
            .map(|child| session(*child))
            .collect();
        under.extend(
            row.tasks
                .iter()
                .filter(|task| task.under.is_none())
                .map(|task| task_key(&task.id)),
        );
        if row.more_tasks > 0 {
            under.push(format!("chatTasksMore:{holder}"));
        }
        if !under.is_empty() {
            children.insert(holder.clone(), under);
        }
        for task in &row.tasks {
            let own: Vec<String> = row
                .tasks
                .iter()
                .filter(|child| child.under.as_deref() == Some(task.id.as_str()))
                .map(|child| task_key(&child.id))
                .collect();
            if !own.is_empty() {
                children.insert(task_key(&task.id), own);
            }
        }
        titles.insert(
            holder.clone(),
            json!({
                "title": row.title,
                "isCustom": row.is_custom,
                "automatic": row.automatic.as_deref().unwrap_or(&row.title),
            }),
        );
    }
    json!({
        "pinned": built.pinned.iter().map(|row| session(*row)).collect::<Vec<_>>(),
        "projects": projects,
        "children": children,
        "titles": titles,
        "hiddenBackground": built.summary.hidden_background,
    })
}

/// The app shows no hint beside 「這臺電腦」, so none is sent: what the case says of it is left out.
fn as_shown(mut expected: Value) -> Value {
    if let Some(projects) = expected["projects"].as_array_mut() {
        for project in projects {
            if project["isThisComputer"] == json!(true) {
                project["hint"] = Value::Null;
            }
        }
    }
    expected
}

#[test]
fn every_case_is_built_as_the_computers_sidebar_shows_it() {
    let cases: Cases = serde_json::from_str(CASES).expect("the cases read");
    assert!(cases.cases.len() >= 10, "the cases are there");
    let words = TitleWords {
        pasted: Box::leak(cases.words.pasted.into_boxed_str()),
        this_computer: Box::leak(cases.words.this_computer.into_boxed_str()),
    };
    for case in &cases.cases {
        let asked = Asked {
            account: account(),
            background: case.show_background,
            words,
        };
        let built = build(&parts_of(case), asked);
        pretty_assertions::assert_eq!(
            answers(&built),
            as_shown(case.expected.clone()),
            "{}",
            case.name
        );
    }
}
