//! A goal from a phone, from its project to the work branch, and what stops and goes on.

use std::path::Path;

use cm_proto::{RemoteAction, RemoteActivityQuery, RemoteOutcome, method};
use serde_json::{Value, json};

use crate::crew_chat::{event, filled, said, took, turn_end};
use crate::setup::Crewed;
use crate::support::{answer, commit, report, report_with, try_git};

const WORDS: &str = "Fix the login page";
const LUCKYS: &str = "lucky.login@example.org";

fn ids(list: &Value) -> Vec<&str> {
    let list = list.as_array().unwrap();
    list.iter().map(|one| one["id"].as_str().unwrap()).collect()
}

/// The last part of a tools server's name opens it.
fn token(server: &str) -> String {
    server.rsplit('/').next().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_from_a_phone_goes_from_its_project_to_the_work_branch() {
    let mut crewed = Crewed::with_full_access().await;
    let (data, lucky) = (crewed.whole.data().to_owned(), crewed.whole.lucky);
    cm_daemon::testing::sign_in_as(&data, lucky, Some(Some(LUCKYS))).unwrap();
    let empty = crewed.overview().await;
    assert_eq!(empty["projects"], json!([]), "{empty}");
    assert_eq!(empty["workers"].as_array().unwrap().len(), 3, "{empty}");

    // A project in a folder the computer named, led by an account.
    let folders = crewed.call("crew.folders", json!({})).await;
    let folder = folders["folders"][0]["id"].clone();
    let create = json!({
        "key": "p1", "name": "Editor", "folders": [folder], "lead": crewed.whole.boss,
    });
    let project = crewed.call("crew.createProject", create.clone()).await;
    let again = crewed.call("crew.createProject", create).await;
    assert_eq!(again["id"], project["id"], "asked again, not made again");
    let project_id = project["id"].as_str().unwrap().to_owned();
    assert_eq!(crewed.overview().await["projects"][0]["id"], project["id"]);
    let watched = crewed.call("crew.watch", json!({})).await;
    let stream = watched["subscription"].as_u64().unwrap();

    // Its first message, once however often it is sent.
    let start = json!({"key": "g1", "project": project_id, "text": WORDS});
    let goal = crewed.call("crew.startGoal", start.clone()).await;
    let goal_id = goal["id"].as_str().unwrap().to_owned();
    assert_eq!(crewed.call("crew.startGoal", start).await["id"], goal["id"]);
    crewed
        .change(stream, |change| {
            change["kind"] == "goal" && change["goal"]["id"] == goal["id"]
        })
        .await;
    let mut lead = crewed.whole.lead(&project_id, &goal_id, WORDS).await;

    // The lead proposes who should be in it; the phone hears of it and applies it.
    let members = lead.call("members", json!({})).await;
    let others = members["others"].as_array().unwrap();
    let cards: Vec<_> = others
        .iter()
        .filter_map(|other| other["worker"].as_str())
        .map(|worker| {
            let name = if worker.starts_with("agent:") {
                "前端"
            } else {
                "後端"
            };
            json!({"name": name, "worker": worker, "reason": "It is free.", "seats": 2})
        })
        .collect();
    assert_eq!(cards.len(), 2, "{members}");
    lead.call(
        "propose_lineup",
        json!({"intro": "兩個人做。", "cards": cards}),
    )
    .await;
    let proposed = crewed
        .change(stream, |change| change["kind"] == "lineup")
        .await;
    assert_eq!(proposed["lineup"]["state"], "pending", "{proposed}");
    let lineups = crewed
        .call("crew.lineups", json!({"project": project_id}))
        .await;
    assert_eq!(lineups["lineups"][0]["cards"].as_array().unwrap().len(), 2);
    let applied = crewed
        .call(
            "crew.applyLineup",
            json!({"lineup": proposed["lineup"]["id"]}),
        )
        .await;
    assert_eq!(applied["state"], "applied", "{applied}");
    lead.hears("The person applied your lineup").await;
    let changed = crewed
        .change(stream, |change| {
            change["kind"] == "project"
                && change["project"]["members"].as_array().unwrap().len() == 3
        })
        .await;
    let names = changed["project"]["members"].to_string();
    assert!(names.contains("前端") && names.contains("後端"), "{names}");

    // The lead hands out work, which the phone sees as a small card of its conversation.
    let handed = json!([
        {"title": "The server", "spec": "Write the server half.", "member": "後端"},
        {"title": "The page", "spec": "Write the page half.", "member": "前端"},
    ]);
    lead.chat.line(event(json!({
        "kind": "tool_start", "id": "c1", "tool": "mcp__crew__start",
        "input": {"tasks": handed}, "agent": null,
    })));
    let tasks = lead.start(handed).await;
    let (server, page) = (tasks[0].as_str(), tasks[1].as_str());
    let answered = json!({"tasks": [
        {"id": server, "title": "The server"}, {"id": page, "title": "The page"},
    ]});
    lead.chat.line(event(json!({
        "kind": "tool_end", "id": "c1", "isError": false, "text": answered.to_string(),
        "agent": null, "task": null, "worktree": null,
    })));
    let goal = crewed
        .until("crew.goal", json!({"goal": goal_id}), |goal| {
            goal["isChatLive"] == true && goal["counts"]["working"] == 2
        })
        .await;
    let opened = crewed
        .call("chat.open", json!({"chat": goal["chat"]}))
        .await["opened"]
        .clone();
    let handed = opened["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["body"]["name"] == "mcp__crew__start")
        .unwrap_or_else(|| panic!("the call is an item: {opened}"));
    assert_eq!(handed["body"]["crew"]["tasks"][1]["id"], page, "{handed}");
    assert!(handed["body"].get("input").is_none() && handed["body"].get("output").is_none());

    // Each in a conversation or a program of its own; the phone reads both.
    let lucky = crewed.whole.member(server, "Write the server half.").await;
    lucky.lines(took("m1", &filled(&lucky).remove(0)));
    lucky.line(said("m1", "I read the server."));
    let codex = crewed.whole.codex.run(page, 1).await;
    codex.given("Write the page half.").await;
    let listed = crewed
        .until("crew.tasks", json!({"goal": goal_id}), |page| {
            let tasks = page["tasks"].as_array().unwrap();
            tasks.len() == 2 && tasks.iter().all(|task| task["state"] == "working")
        })
        .await;
    assert_eq!(listed["total"], 2);
    let server_chat = crewed
        .until("crew.taskDetail", json!({"task": server}), |detail| {
            detail["task"]["isChatLive"] == true
        })
        .await["task"]["chat"]
        .clone();
    let opened = crewed.call("chat.open", json!({"chat": server_chat})).await;
    assert!(
        opened.to_string().contains("I read the server."),
        "{opened}"
    );

    // Codex asks the person; the phone is told, answers, and is told it is settled.
    let mut trees = Vec::new();
    for task in [server, page] {
        trees.push(crewed.whole.task(task).await.worktree.unwrap());
    }
    let followed = crewed.call("crew.followTask", json!({"task": page})).await;
    let transcript = followed["subscription"].as_u64().unwrap();
    let mut tools = crewed.whole.agent_tools(&codex.server()).await;
    let asked = json!({
        "question": format!("Which colour for {}/app.txt?", trees[1]),
        "options": ["Red", "Blue"], "to": "you",
    });
    answer(tools.call("ask", asked).await.unwrap()).unwrap();
    codex.tell("say", "I asked.");
    crewed
        .change(transcript, |batch| {
            batch["task"] == page && batch["events"].to_string().contains("I asked.")
        })
        .await;
    let asking = crewed
        .change(stream, |change| {
            change["kind"] == "task" && change["task"]["next"] == "you"
        })
        .await["task"]
        .clone();
    assert_eq!(asking["id"], page);
    let question = &asking["question"];
    assert_eq!(question["text"]["text"], "Which colour for app.txt?");
    assert_eq!(ids(&crewed.overview().await["tasks"]), [page]);
    let pushed = crewed.pushed(|push| push.crew.is_some()).await;
    let crew = pushed.crew.clone().unwrap();
    assert_eq!(crew.task.as_deref(), Some(page));
    assert_eq!(crew.goal.as_deref(), Some(goal_id.as_str()));
    assert!(
        pushed
            .fallback
            .contains("前端等你回答：Which colour for app.txt?"),
        "{}",
        pushed.fallback
    );
    let wrong = crewed
        .refused(
            "crew.answer",
            json!({"task": page, "question": "q_other", "answer": "Red"}),
        )
        .await;
    assert!(
        matches!(wrong, cm_remote::api::ApiError::Crew { .. }),
        "{wrong:?}"
    );
    let told = crewed
        .call(
            "crew.answer",
            json!({"task": page, "question": question["id"], "answer": "Blue."}),
        )
        .await;
    assert_eq!(told["state"], "working", "{told}");
    codex.given("Blue.").await;
    crewed
        .pushed(|push| {
            push.kind == cm_remote::PushMessageKind::Withdraw
                && push.collapse_id == pushed.collapse_id
        })
        .await;

    // Both change the same file and report.
    commit(Path::new(&trees[0]), "app.txt", "hello, server\n");
    commit(Path::new(&trees[1]), "app.txt", "hello, page\n");
    report_with(&mut tools, "The page is blue", &["app.txt"]).await;
    codex.tell("say", "Done.");
    let mut lucky_tools = crewed.whole.member_tools(crewed.whole.lucky, &lucky).await;
    report(&mut lucky_tools, "The server answers").await;
    lucky.lines([said("m1", "Done."), turn_end("m1")]);
    for task in [server, page] {
        let detail = crewed
            .until("crew.taskDetail", json!({"task": task}), |detail| {
                detail["task"]["state"] == "done"
            })
            .await;
        assert_eq!(detail["files"][0]["path"], "app.txt", "{detail}");
    }
    // What it named comes without the heading 駕駛員 reads over it, from the start or by pages.
    let reported = "The page is blue\n\n- app.txt";
    let detail = crewed.call("crew.taskDetail", json!({"task": page})).await;
    assert_eq!(detail["report"]["text"], reported, "{detail}");
    let pages = json!({"task": page, "of": "report", "offset": 0});
    let whole = crewed.call("crew.taskText", pages).await;
    assert_eq!(whole["text"], reported, "{whole}");
    let transcript = crewed
        .call("crew.transcript", json!({"task": page, "limit": 50}))
        .await;
    assert!(
        transcript["events"].to_string().contains("I asked."),
        "{transcript}"
    );

    // Merged from the phone: the second conflicts, and is sent back to solve it.
    let merged = crewed
        .call("crew.mergeTasks", json!({"tasks": [server, page]}))
        .await;
    assert_eq!(merged["merges"][0]["result"], "merged", "{merged}");
    assert_eq!(merged["merges"][1]["result"], "conflict", "{merged}");
    assert_eq!(merged["merges"][1]["files"], json!(["app.txt"]));
    let send = json!({"key": "s1", "task": page, "text": "Solve app.txt.", "interrupt": false});
    let sent = crewed.call("crew.send", send.clone()).await;
    assert_eq!(sent["when"], "resumes", "{sent}");
    assert_eq!(crewed.call("crew.send", send).await["id"], sent["id"]);
    let resumed = crewed.whole.codex.run(page, 2).await;
    assert_eq!(resumed.how(), "thread/resume");
    resumed.given("Solve app.txt.").await;
    let mut tools = crewed.whole.agent_tools(&resumed.server()).await;
    let tree = Path::new(&trees[1]);
    assert!(!try_git(tree, &["merge", "-q", &format!("cm/goal/{goal_id}")]).0);
    commit(tree, "app.txt", "hello, server and page\n");
    report(&mut tools, "Both halves are in").await;
    resumed.tell("say", "Solved.");
    crewed
        .until("crew.taskDetail", json!({"task": page}), |detail| {
            detail["task"]["state"] == "done"
        })
        .await;
    let merged = crewed
        .call("crew.mergeTasks", json!({"tasks": [page]}))
        .await;
    assert_eq!(merged["merges"][0]["result"], "merged", "{merged}");

    // Into the work branch.
    let landed = crewed.call("crew.landGoal", json!({"goal": goal_id})).await;
    assert_eq!(landed["landing"]["state"], "landed", "{landed}");
    assert_eq!(landed["landing"]["into"], "main");
    let text = std::fs::read_to_string(crewed.whole.repo.join("app.txt")).unwrap();
    assert_eq!(text, "hello, server and page\n");
    let closed = crewed
        .call("crew.tasks", json!({"goal": goal_id, "closed": true}))
        .await;
    assert_eq!(closed["tasks"].as_array().unwrap().len(), 2, "{closed}");
    for (project, total) in [(project_id.as_str(), 2), ("g00000", 0)] {
        let both = json!({"project": project, "goal": goal_id, "closed": true});
        let closed = crewed.call("crew.tasks", both).await;
        assert_eq!(
            closed["total"], total,
            "of the project and the goal: {closed}"
        );
    }

    // What is said to the lead reaches it, once however often it is sent.
    let words = json!({"goal": goal_id, "key": "w1", "text": "What is left?"});
    crewed.call("crew.sendGoal", words.clone()).await;
    crewed.call("crew.sendGoal", words).await;
    crate::crew_chat::entered(&lead.chat, "What is left?").await;
    assert_eq!(lead.told("What is left?"), 1);

    let activity = crewed
        .app
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: crewed.phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    for (action, subject, times) in [
        (RemoteAction::CrewProject, None, 1),
        (RemoteAction::CrewStartGoal, Some(project_id.as_str()), 1),
        (RemoteAction::CrewAnswer, Some(page), 2),
        (RemoteAction::CrewMerge, Some(server), 1),
        (RemoteAction::CrewLand, Some(goal_id.as_str()), 1),
    ] {
        let found = activity
            .iter()
            .filter(|entry| entry.action == action && entry.conversation.as_deref() == subject)
            .count();
        assert_eq!(found, times, "{action:?} of {activity:#?}");
    }
    let refused = activity
        .iter()
        .filter(|entry| entry.action == RemoteAction::CrewAnswer)
        .map(|entry| entry.outcome);
    assert_eq!(
        refused.collect::<Vec<_>>(),
        [RemoteOutcome::Succeeded, RemoteOutcome::Failed],
        "the newest first"
    );

    let mut kept = trees;
    kept.extend([
        token(&lead.chat.own_server().unwrap()),
        token(&lucky.own_server().unwrap()),
        token(&codex.server()),
        token(&resumed.server()),
        LUCKYS.to_owned(),
    ]);
    crewed.assert_kept_to_itself(&kept);
    crewed.whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_stops_and_goes_on_from_a_phone() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let mut lead = crewed.whole.goal(&project.id, WORDS).await;
    let goal = lead.goal.id.clone();
    let task = lead
        .start(json!([{"title": "The page", "spec": "Write the page.", "member": "前端"}]))
        .await
        .remove(0);
    let codex = crewed.whole.codex.run(&task, 1).await;
    codex.given("Write the page.").await;
    let watched = crewed.call("crew.watch", json!({})).await;
    let stream = watched["subscription"].as_u64().unwrap();

    let paused = crewed.call("crew.pauseAll", json!({})).await;
    assert_eq!(paused["isPaused"], true, "{paused}");
    crewed
        .change(stream, |change| {
            change["kind"] == "pause" && change["pause"]["isPaused"] == true
        })
        .await;
    codex.interrupted().await;
    let started = crewed
        .call(
            "crew.startGoal",
            json!({"key": "g2", "project": project.id, "text": "Another"}),
        )
        .await;
    let waits = crewed
        .until("crew.goal", json!({"goal": started["id"]}), |goal| {
            goal["state"] == "waiting"
        })
        .await;
    assert_eq!(waits["waiting"]["reason"], "paused", "{waits}");
    let resumed = crewed.call("crew.resumeAll", json!({})).await;
    assert_eq!(resumed["isPaused"], false, "{resumed}");
    crewed
        .change(stream, |change| {
            change["kind"] == "pause" && change["pause"]["isPaused"] == false
        })
        .await;
    crewed.whole.codex.run(&task, 2).await;

    // One member, then one task, then the goal and all of it.
    let members = crewed.overview().await["projects"][0]["members"].clone();
    let members = members.as_array().unwrap();
    let front = members.iter().find(|one| one["name"] == "前端").unwrap();
    let hold = json!({"project": project.id, "member": front["id"], "isHeld": true});
    let held = crewed.call("crew.holdMember", hold).await;
    let held = held["members"].as_array().unwrap();
    assert!(held.iter().any(|one| one["isHeld"] == true), "{held:?}");
    let stopped = crewed.call("crew.stopTask", json!({"task": task})).await;
    assert_eq!(stopped["id"], task.as_str());
    let stopped = crewed
        .until("crew.taskDetail", json!({"task": task}), |detail| {
            detail["task"]["state"] == "stopped"
        })
        .await;
    assert_eq!(stopped["task"]["next"], "lead", "{stopped}");
    let stopped = crewed.call("crew.stopGoal", json!({"goal": goal})).await;
    assert_eq!(stopped["id"], goal.as_str());
    crewed.assert_kept_to_itself(&[]);
    crewed.whole.stop().await;
}
