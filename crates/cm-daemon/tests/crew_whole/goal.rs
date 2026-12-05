//! A goal from its first message to the work branch.

use std::path::Path;

use cm_proto::{
    ApplyCrewLineup, CrewClosedHow, CrewTaskState, OpenCrewGoal, SendCrewGoal, TeamMemberRef,
    method,
};
use serde_json::json;

use crate::crew_chat::{entered, said, took, turn_end};
use crate::support::{Whole, answer, commit, git, report, report_with, try_git};

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_goes_from_its_first_message_to_the_work_branch() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    let mut lead = whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();
    assert!(
        lead.chat
            .own_server()
            .unwrap()
            .starts_with(&format!("builtin:crew/lead/{goal}/"))
    );

    // The lead proposes who should be in it; the person applies it.
    let members = lead.call("members", json!({})).await;
    let others: Vec<&str> = members["others"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|other| other["worker"].as_str())
        .collect();
    assert_eq!(others.len(), 2, "{members}");
    let cards: Vec<_> = others
        .iter()
        .map(|worker| {
            let name = if worker.starts_with("agent:") {
                "前端"
            } else {
                "後端"
            };
            json!({"name": name, "worker": worker, "reason": "It is free.", "seats": 2})
        })
        .collect();
    let proposed = lead
        .call(
            "propose_lineup",
            json!({"intro": "兩個人做。", "cards": cards}),
        )
        .await;
    let lineup = whole.lineups(&project.id).await.remove(0);
    assert_eq!(proposed["lineup"], lineup.id.as_str());
    let applied = ApplyCrewLineup {
        lineup: lineup.id,
        members: None,
    };
    whole
        .cli
        .call::<method::CrewApplyLineup>(applied)
        .await
        .unwrap();
    lead.hears("The person applied your lineup").await;
    let project = whole.project_now(&project.id).await;
    assert_eq!(project.members.len(), 3);

    // One task each, side by side, each in a worktree of its own.
    let ids = lead
        .start(json!([
            {"title": "The server", "spec": "Write the server half.", "member": "後端"},
            {"title": "The page", "spec": "Write the page half.", "member": "前端", "ref": "#12"},
        ]))
        .await;
    let (server, page) = (ids[0].as_str(), ids[1].as_str());
    let lucky = whole.member(server, "Write the server half.").await;
    lucky.lines(took("m1", &entered_first(&lucky)));
    let codex = whole.codex.run(page, 1).await;
    assert_eq!(codex.how(), "thread/start");
    assert_eq!(codex.given("Write the page half.").await, "turn/start");
    let both = [
        whole.until_state(server, CrewTaskState::Working).await,
        whole
            .until(page, "in its thread", |task| task.session.is_some())
            .await,
    ];
    assert_eq!(both[0].worker, TeamMemberRef::Account(whole.lucky));
    assert_eq!(both[1].session.as_deref(), Some(codex.thread()));
    let [server_tree, page_tree] = both.each_ref().map(|task| task.worktree.clone().unwrap());
    assert_ne!(server_tree, page_tree);
    assert_eq!(whole.worktrees().len(), 4, "{:?}", whole.worktrees());
    for secret in [whole.boss.to_string(), whole.lucky.to_string()] {
        assert!(!codex.instructions().contains(&secret));
    }

    // Codex asks, ends its turn, and goes on with the lead's answer.
    let mut tools = whole.agent_tools(&codex.server()).await;
    let asked = json!({"question": "Which colour?", "options": ["Red", "Blue"]});
    answer(tools.call("ask", asked).await.unwrap()).unwrap();
    codex.tell("say", "I asked.");
    whole.until_state(page, CrewTaskState::Asking).await;
    let news = lead.hears("Which colour?").await;
    assert!(news.contains(page), "{news}");
    let told = lead
        .call("answer", json!({"task": page, "answer": "Blue."}))
        .await;
    assert_eq!(told["task"]["state"], "working", "{told}");
    codex.given("Blue.").await;
    whole.until_state(page, CrewTaskState::Working).await;

    // Both change the same file and report.
    commit(Path::new(&server_tree), "app.txt", "hello, server\n");
    commit(Path::new(&page_tree), "app.txt", "hello, page\n");
    report_with(&mut tools, "The page is blue", &["app.txt"]).await;
    codex.tell("say", "Done.");
    let mut lucky_tools = whole.member_tools(whole.lucky, &lucky).await;
    report(&mut lucky_tools, "The server answers").await;
    lucky.lines([said("m1", "Done."), turn_end("m1")]);
    for task in [server, page] {
        whole.until_state(task, CrewTaskState::Done).await;
    }
    // Reports wait for the lead's turn to end and come as one.
    let news = lead.hears_after("lead", "t2", "The server answers").await;
    assert!(news.contains("The page is blue"), "{news}");
    let changed = whole.detail(page).await;
    assert_eq!(changed.files.len(), 1);
    assert_eq!(
        changed.report.as_deref(),
        Some("The page is blue\n\n- app.txt")
    );
    let read = lead.call("read", json!({"task": page})).await;
    assert!(
        read["report"]
            .as_str()
            .unwrap()
            .contains("Files:\n- app.txt"),
        "the lead's is as it was: {read}"
    );

    // The second does not merge: the lead sends it back to solve the conflict.
    let merged = lead.call("merge", json!({"tasks": [server, page]})).await;
    let results = merged["results"].as_array().unwrap();
    assert_eq!(results[0]["result"], "merged", "{merged}");
    assert_eq!(results[1]["result"], "conflict", "{merged}");
    assert_eq!(results[1]["files"], json!(["app.txt"]));
    let sent = lead
        .call(
            "send",
            json!({"task": page, "text": "Merge the goal's branch into yours and solve app.txt."}),
        )
        .await;
    assert_eq!(sent["sent"], "resumes", "{sent}");
    // Its program ended for the merge: the same thread goes on.
    let again = whole.codex.run(page, 2).await;
    assert_eq!(again.how(), "thread/resume");
    assert_eq!(again.thread(), codex.thread());
    again.given("solve app.txt").await;
    let late = answer(tools.call("note", json!({"text": "late"})).await.unwrap());
    assert!(late.is_err(), "the run before it can do nothing: {late:?}");
    let mut tools = whole.agent_tools(&again.server()).await;
    whole.until_state(page, CrewTaskState::Working).await;
    let goal_branch = format!("cm/goal/{goal}");
    let page_tree = Path::new(&page_tree);
    assert!(!try_git(page_tree, &["merge", "-q", &goal_branch]).0);
    commit(page_tree, "app.txt", "hello, server and page\n");
    report(&mut tools, "Both halves are in").await;
    again.tell("say", "Solved.");
    lead.hears_after("t2", "t3", "Both halves are in").await;
    let merged = lead.call("merge", json!({"tasks": [page]})).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    assert_eq!(whole.worktrees().len(), 2, "theirs are gone");

    // The goal lands on main, and nothing of it stays but its history.
    let landed = lead.call("land", json!({})).await;
    assert_eq!(landed["landing"]["state"], "landed", "{landed}");
    assert_eq!(landed["landing"]["into"], "main");
    let text = std::fs::read_to_string(whole.repo.join("app.txt")).unwrap();
    assert_eq!(text, "hello, server and page\n");
    assert_eq!(git(&whole.repo, &["status", "--porcelain", "-uno"]), "");
    assert_eq!(whole.worktrees().len(), 1, "{:?}", whole.worktrees());
    assert!(
        whole
            .branches()
            .iter()
            .all(|branch| branch == "main" || *branch == goal_branch),
        "{:?}",
        whole.branches()
    );
    let closed = whole.tasks(&goal, true).await;
    assert_eq!(closed.len(), 2);
    for task in closed {
        assert_eq!(task.closed.unwrap().how, CrewClosedHow::Merged);
    }
    assert!(whole.tasks(&goal, false).await.is_empty());

    // The person speaks to the goal, which reads it in the same turn.
    let words = SendCrewGoal {
        goal: goal.clone(),
        key: "k1".into(),
        text: "Thanks, what is left?".into(),
        images: Vec::new(),
    };
    whole.cli.call::<method::CrewSendGoal>(words).await.unwrap();
    entered(&lead.chat, "what is left?").await;
    let same = whole
        .cli
        .call::<method::CrewOpenGoal>(OpenCrewGoal { goal, anew: false })
        .await
        .unwrap();
    assert_eq!(same.chat, lead.goal.chat);
    whole.stop().await;
}

/// The message its first turn was given, whole.
fn entered_first(chat: &cm_daemon::testing::ScriptedConversation) -> String {
    crate::crew_chat::filled(chat).remove(0)
}
