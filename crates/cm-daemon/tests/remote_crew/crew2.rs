//! A phone that asked for 協作 as the second phone version shows it (`crew2`): 駕駛員's question
//! reaches its inbox and is answered there, a member's command is read whole and approved, and
//! worktrees, jobs and the rest are read by id. A phone that did not ask reads what it did before.

use std::fmt::Write as _;
use std::path::Path;

use cm_proto::{RemoteAction, RemoteActivityQuery, RemoteOutcome, method};
use cm_remote::api::limits::CREW_PAGE_BYTES;
use cm_remote::api::{ApiError, CrewRefusal};
use serde_json::{Value, json};

use crate::setup::Crewed;
use crate::support::{answer, commit};

/// What the member asks to run.
const COMMAND: &str = "rm -rf build && make";
/// Lines of a new file, one hunk larger than a page.
const BIG_LINES: usize = 3000;

fn items<'a>(inbox: &'a Value, kind: &str) -> Vec<&'a Value> {
    inbox["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["kind"] == kind)
        .collect()
}

fn big_file() -> String {
    let mut text = String::new();
    for line in 0..BIG_LINES {
        let _ = writeln!(
            text,
            "第 {line:04} 行：一個月的雨量，晴時多雲偶陣雨，氣溫二十到二十八度"
        );
    }
    text
}

/// Every page of a file's hunks by `next`: each page within its bytes and nothing cut, each
/// hunk numbered from where the one before it ended. The lines added in all.
async fn read_whole(crewed: &mut Crewed, task: &str, file: &Value) -> (usize, usize) {
    let (mut added, mut pages, mut next_line) = (0, 0, 1);
    let mut after: Option<Value> = None;
    loop {
        let mut query = json!({"task": task, "file": file["id"]});
        if let Some(after) = &after {
            query["after"] = after.clone();
        }
        let read = crewed.call("crew.taskDiff", query).await;
        pages += 1;
        assert!(read.to_string().len() <= CREW_PAGE_BYTES, "page {pages}");
        assert_eq!(read["isCut"], false, "page {pages} cut");
        for hunk in read["hunks"].as_array().unwrap() {
            assert_eq!(hunk["newStart"], next_line, "page {pages}");
            let lines = hunk["lines"].as_array().unwrap();
            assert_eq!(hunk["newLines"], lines.len(), "page {pages}");
            next_line += lines.len();
            added += lines
                .iter()
                .filter(|line| line.as_str().unwrap().starts_with('+'))
                .count();
        }
        match read.get("next") {
            Some(next) => after = Some(next.clone()),
            None => return (added, pages),
        }
        assert!(pages < 20, "pages without an end");
    }
}

pub(crate) async fn with_crew2(crewed: &mut Crewed) {
    let described = crewed
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1}, "features": ["crew2"]}),
        )
        .await;
    assert_eq!(described["features"], json!(["crew2"]), "{described}");
    let methods = described["methods"].as_array().unwrap();
    for method in [
        "crew.inbox",
        "crew.approve",
        "crew.worktrees",
        "crew.agents",
    ] {
        assert!(methods.contains(&json!(method)), "{method}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_with_crew2_answers_its_lead_and_approves_a_command_it_read_whole() {
    let mut crewed = Crewed::with_full_access().await;
    with_crew2(&mut crewed).await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let watched = crewed.call("crew.watch", json!({})).await;
    let stream = watched["subscription"].as_u64().unwrap();
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();

    // 駕駛員 asks; the phone hears the inbox changed and reads the question there.
    let asked = json!({
        "question": "Which database?", "options": ["SQLite", "Postgres"],
        "recommended": "SQLite",
    });
    lead.call("ask_user", asked).await;
    let project_id = project.id.clone();
    crewed
        .change(stream, |change| {
            change["kind"] == "inbox" && change["project"] == project_id.as_str()
        })
        .await;
    let inbox = crewed
        .call("crew.inbox", json!({"project": project.id}))
        .await;
    let ask = items(&inbox, "ask")[0].clone();
    assert_eq!(ask["options"], json!(["SQLite", "Postgres"]), "{inbox}");
    assert_eq!(ask["recommended"], "SQLite");
    let shown = crewed.call("crew.goal", json!({"goal": goal})).await;
    assert_eq!(shown["asks"][0]["id"], ask["id"], "{shown}");
    let slash = json!({"goal": goal, "ask": ask["id"], "answer": "/clear"});
    assert!(matches!(
        crewed.refused("crew.answerAsk", slash).await,
        ApiError::Unsupported { .. } | ApiError::Crew { .. } | ApiError::Invalid { .. }
    ));
    let answered = json!({"goal": goal, "ask": ask["id"], "answer": "SQLite"});
    let after = crewed.call("crew.answerAsk", answered).await;
    assert!(after.get("asks").is_none(), "{after}");
    lead.hears("SQLite").await;

    // A member asks the person to run a command: the phone reads it whole and approves it.
    let page = lead
        .start(json!([{"title": "The page", "spec": "Write the page.", "member": "前端"}]))
        .await
        .remove(0);
    let codex = crewed.whole.codex.run(&page, 1).await;
    let working = crewed
        .whole
        .until(&page, "in its worktree", |task| task.worktree.is_some())
        .await;
    let worktree = working.worktree.unwrap();
    commit(Path::new(&worktree), "page.txt", "a page\n");
    commit(Path::new(&worktree), "big.txt", &big_file());
    let mut tools = crewed.whole.agent_tools(&codex.server()).await;
    let ask = json!({"question": "May I clean the build?", "command": COMMAND, "to": "you"});
    answer(tools.call("ask", ask).await.unwrap()).unwrap();
    codex.tell("say", "Asked.");
    let detail = crewed
        .until("crew.taskDetail", json!({"task": page}), |detail| {
            detail["task"]["question"]["command"].is_object()
        })
        .await;
    let question = &detail["task"]["question"];
    assert_eq!(question["kind"], "command", "{detail}");
    assert_eq!(question["command"]["text"], COMMAND);
    assert!(question["command"].get("isCut").is_none(), "{detail}");
    let inbox = crewed
        .call("crew.inbox", json!({"project": project.id}))
        .await;
    let card = items(&inbox, "approval")[0].clone();
    assert_eq!(card["command"]["text"], COMMAND, "{inbox}");
    let approve = json!({"task": page, "question": question["id"], "approve": true});
    let approved = crewed.call("crew.approve", approve.clone()).await;
    assert!(approved.get("question").is_none(), "{approved}");
    // Answered already: nothing is approved twice.
    assert_eq!(
        crewed.refused("crew.approve", approve).await,
        ApiError::Crew {
            reason: CrewRefusal::Answered,
            field: Some("question".into()),
            line: None
        }
    );

    // Its worktree and the agents are read by id and name, nothing of where they are.
    let worktrees = crewed
        .call("crew.worktrees", json!({"project": project.id}))
        .await;
    let tree = worktrees["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tree| tree["task"] == page.as_str())
        .cloned()
        .unwrap_or_else(|| panic!("{worktrees}"));
    assert!(!tree["name"].as_str().unwrap().contains('/'), "{tree}");
    let unknown = json!({"project": project.id, "id": "w0", "confirm": true});
    assert!(matches!(
        crewed.refused("crew.removeWorktree", unknown).await,
        ApiError::NotFound { .. }
    ));
    for (method, body) in [
        ("crew.jobs", json!({"project": project.id})),
        ("crew.watches", json!({"project": project.id})),
        ("crew.machines", json!({"project": project.id})),
        ("crew.oldWorktrees", json!({"project": project.id})),
        (
            "crew.digest",
            json!({"project": project.id, "day": "today"}),
        ),
        ("crew.taskDiff", json!({"task": page})),
    ] {
        let read = crewed.call(method, body).await;
        assert!(read.is_object(), "{method}: {read}");
    }
    let diff = crewed.call("crew.taskDiff", json!({"task": page})).await;
    let file = diff["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == "page.txt")
        .cloned()
        .unwrap_or_else(|| panic!("{diff}"));
    let hunks = crewed
        .call("crew.taskDiff", json!({"task": page, "file": file["id"]}))
        .await;
    assert_eq!(hunks["hunks"][0]["lines"][0], "+a page", "{hunks}");
    // A new file of one hunk larger than a page is read whole, a page at a time.
    let big = diff["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == "big.txt")
        .cloned()
        .unwrap_or_else(|| panic!("{diff}"));
    let (added, pages) = read_whole(&mut crewed, &page, &big).await;
    assert_eq!(added, BIG_LINES, "in {pages} pages");
    assert!(pages > 1, "one hunk over pages: {pages}");
    crewed.assert_kept_to_itself(&[]);

    // The agents' programs are shown as settings: the home folder as `~`.
    let agents = crewed
        .call("crew.agents", json!({"project": project.id}))
        .await;
    assert!(!agents["agents"].as_array().unwrap().is_empty(), "{agents}");

    // The computer's log of the phone shows what it did here, newest first.
    let activity = crewed
        .app
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: crewed.phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    let of = |action: RemoteAction| -> Vec<RemoteOutcome> {
        activity
            .iter()
            .filter(|entry| entry.action == action)
            .map(|entry| entry.outcome)
            .collect()
    };
    assert_eq!(
        of(RemoteAction::CrewAsk).first(),
        Some(&RemoteOutcome::Succeeded),
        "{activity:?}"
    );
    assert_eq!(
        of(RemoteAction::CrewApprove),
        [RemoteOutcome::Failed, RemoteOutcome::Succeeded],
        "answered already the second time: {activity:?}"
    );
    assert_eq!(
        of(RemoteAction::CrewWorktree),
        [RemoteOutcome::Failed],
        "{activity:?}"
    );

    // A phone that did not ask reads the task and the goal as the first version shows them.
    crewed.phone.connect().await;
    let older = crewed.call("crew.goal", json!({"goal": goal})).await;
    assert!(
        older.get("asks").is_none() && older.get("record").is_none(),
        "{older}"
    );
    let older = crewed.call("crew.tasks", json!({"goal": goal})).await;
    let text = older.to_string();
    for word in ["actualReason", "handIn", "buildQueue", "\"command\""] {
        assert!(!text.contains(word), "{word} in {text}");
    }
}
