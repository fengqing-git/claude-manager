//! Collaboration started from 桌面版 (Claude Desktop's Code tab in Main's Linux) end to end,
//! with the simulated runtime and workers the test plays (`docs/delegation.md`〈從桌面版派工〉):
//! Main's Claude Desktop opens with Claude Manager's plugin, whose `.mcp.json` connects the
//! `team` server as `builtin:team/desktop`; Main's Linux reports the Code tab's Claude Code
//! the way its helper reads `~/.claude/sessions/<pid>.json` (a copy Claude Desktop keeps under
//! `~/.config/Claude/claude-code/`, marked `cmDesktop`); that process hands out a task through
//! the plugin's server with the pid and `CLAUDE_CODE_SESSION_ID` `cm-mcp connect` gives. The
//! task belongs to that conversation and says it is Claude Desktop's; its review waits while
//! Claude Desktop is open, its news goes with the conversation's next team call, and once
//! Claude Desktop closes it is reviewed in the background.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_desktop` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::time::Duration;

use cm_client::{DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_proto::TeamJobState;
use serde_json::{Value, json};
use tokio::time::Instant;
use work_orders_support::worker::Run;
use work_orders_support::{Factory, Setup, WAIT, session};

/// The Code tab's Claude Code, as Main's Linux sees it.
const PID: u32 = 4242;
/// How long news may wait before its review: 20 seconds to settle, and a pass every 15.
const REVIEW_WAIT: Duration = Duration::from_secs(60);

/// Opens Main's Claude Desktop and waits for it to run; it stays open while the tunnel lives.
async fn open_desktop(factory: &Factory) -> DesktopTunnel {
    let mut tunnel = open_desktop_app(&factory.daemon().options(), "Main")
        .await
        .unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Ready => return,
                DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                DesktopEvent::Bytes(bytes) => assert!(bytes.is_empty(), "bytes before ready"),
                other => panic!("Claude Desktop did not open: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    tunnel
}

/// The server id the plugin's `.mcp.json` has `cm-mcp connect` name for `team`.
fn plugin_team_server(factory: &Factory) -> String {
    let launch =
        cm_daemon::testing::desktop_launch(factory.daemon().paths.data_dir(), factory.main)
            .unwrap();
    let servers: Value =
        serde_json::from_str(launch["plugin"][".mcp.json"].as_str().unwrap()).unwrap();
    let args = servers["mcpServers"]["team"]["args"].as_array().unwrap();
    assert_eq!(args[0], "connect");
    let hooks: Value =
        serde_json::from_str(launch["plugin"]["hooks/hooks.json"].as_str().unwrap()).unwrap();
    let guide = hooks["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(
        guide.contains("mcp__plugin_cm-desktop_team__"),
        "each session learns the tools' names there: {guide}"
    );
    args[1].as_str().unwrap().to_owned()
}

/// Main's Linux says the Code tab's Claude Code holds `conversation` (or nothing).
fn code_tab_holds(factory: &Factory, conversation: Option<&str>) {
    let line = conversation.map(|conversation| {
        json!({"pid": PID, "sessionId": conversation, "status": "idle", "cmDesktop": true})
            .to_string()
    });
    let lines: Vec<&str> = line.iter().map(String::as_str).collect();
    cm_daemon::testing::open_conversations(factory.daemon().paths.data_dir(), factory.main, &lines)
        .unwrap();
}

/// Calls the team tool `name` as the Code tab's Claude Code, through `server`; the JSON the
/// tool answered with.
async fn code_tab_calls(
    factory: &Factory,
    server: &str,
    started_in: &str,
    name: &str,
    arguments: Value,
) -> Value {
    let result = cm_daemon::testing::team_tool_through(
        factory.daemon().paths.data_dir(),
        factory.main,
        server,
        &factory.repo,
        PID,
        Some(started_in),
        name,
        arguments,
    )
    .await
    .unwrap();
    assert_eq!(result["isError"], false, "{name}: {result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

/// Main wakes for every routine review at once; the Code tab, in `conversation`, hands Alpha
/// one task, which Alpha reports on. The task's id.
async fn handed_out_in_desktop(factory: &mut Factory, server: &str, conversation: &str) -> String {
    factory
        .ok(
            "team.setReviewPolicy",
            json!({"instance": "Main", "digestMinutes": 0}),
        )
        .await;
    // It started in another conversation and moved on (/clear): the registration says which.
    let started_in = session();
    let created = code_tab_calls(
        factory,
        server,
        &started_in,
        "create_tasks",
        json!({"tasks": [{"title": "Fix login", "task": "Fix the login test.",
            "eligibility": {"accounts": ["Alpha"]}}]}),
    )
    .await;
    let job = created["jobs"][0]["job"].as_str().unwrap().to_owned();
    let handed = factory.job(&job).await;
    assert_eq!(handed.conversation.as_deref(), Some(conversation));
    assert!(handed.from_desktop, "{handed:?}");
    let mut run = factory.workers.take_job(&job).await;
    let worker_conversation = session();
    run.start(&worker_conversation);
    run.report(&worker_conversation, "## Done\nThe login test passes.");
    factory.until_state(&job, TeamJobState::Review).await;
    job
}

fn is_review_of(run: &Run, conversation: &str) -> bool {
    run.option("--resume") == Some(conversation)
        && !run.args.iter().any(|arg| arg == "--input-format")
}

async fn acceptance(factory: &Factory, conversation: &str) -> Option<Value> {
    factory
        .ok("team.acceptances", Value::Null)
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|acceptance| acceptance["conversation"] == conversation)
        .cloned()
}

async fn until_held_in_desktop(factory: &Factory, conversation: &str) -> Value {
    let deadline = Instant::now() + REVIEW_WAIT;
    loop {
        if let Some(found) = acceptance(factory, conversation)
            .await
            .filter(|found| found["state"] == "held")
        {
            assert_eq!(found["reason"], "conversation_in_desktop", "{found:#}");
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "the review never held for Claude Desktop: {:#?}",
            acceptance(factory, conversation).await
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn reviews_of(factory: &Factory, conversation: &str) -> usize {
    factory
        .workers
        .unclaimed()
        .iter()
        .filter(|run| is_review_of(run, conversation))
        .count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_from_claude_desktop_is_its_conversations_and_hears_back_with_its_next_call() {
    let mut factory = Factory::start(Setup::default()).await;
    let _desktop = open_desktop(&factory).await;
    let server = plugin_team_server(&factory);
    assert_eq!(server, "builtin:team/desktop");
    let conversation = session();
    code_tab_holds(&factory, Some(&conversation));
    let job = handed_out_in_desktop(&mut factory, &server, &conversation).await;

    // Nobody can type into Claude Desktop, and nothing may write beside it.
    let held = until_held_in_desktop(&factory, &conversation).await;
    assert_eq!(held["jobs"], json!([job]));
    let notifications = factory.ok("team.notifications", Value::Null).await;
    assert_eq!(
        notifications.as_array().unwrap().len(),
        1,
        "{notifications}"
    );
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert_eq!(
        reviews_of(&factory, &conversation),
        0,
        "no background review"
    );

    // The conversation's next team call takes the news, with where the task stands.
    let answer = code_tab_calls(&factory, &server, &session(), "list_tasks", json!({})).await;
    let update = &answer["taskUpdates"][0];
    assert_eq!(update["job"], job.as_str(), "{answer:#}");
    assert_eq!(update["kind"], "finished");
    assert_eq!(update["state"], "review");
    assert!(
        update["text"]
            .as_str()
            .unwrap()
            .contains("The login test passes.")
    );
    let notifications = factory.ok("team.notifications", Value::Null).await;
    assert!(
        notifications.as_array().unwrap().is_empty(),
        "heard there: {notifications}"
    );
    // It reviews there, as it would in a terminal.
    let accepted = code_tab_calls(
        &factory,
        &server,
        &session(),
        "accept",
        json!({"job": job, "note": "Merged and tested in Claude Desktop."}),
    )
    .await;
    assert_eq!(accepted["state"], "done", "{accepted:#}");
    assert_eq!(factory.job(&job).await.state, TeamJobState::Done);
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_desktop_closing_lets_its_conversation_be_reviewed_in_the_background() {
    let mut factory = Factory::start(Setup::default()).await;
    let desktop = open_desktop(&factory).await;
    let server = plugin_team_server(&factory);
    let conversation = session();
    code_tab_holds(&factory, Some(&conversation));
    let job = handed_out_in_desktop(&mut factory, &server, &conversation).await;
    until_held_in_desktop(&factory, &conversation).await;

    // Its Claude Code ended, but Claude Desktop is open and may resume it any moment.
    code_tab_holds(&factory, None);
    tokio::time::sleep(Duration::from_secs(20)).await;
    until_held_in_desktop(&factory, &conversation).await;
    assert_eq!(reviews_of(&factory, &conversation), 0);

    drop(desktop);
    let mut run = factory
        .workers
        .take("the background review", |run| {
            is_review_of(run, &conversation)
        })
        .await;
    assert_eq!(run.cwd, factory.repo, "in the conversation's folder");
    let message = run.heard("[Collaboration update]").await;
    assert!(
        message.contains(&job) || message.contains("T-0001"),
        "{message}"
    );
    run.start(&conversation);
    factory.accept(&job, "Reviewed in the background.").await;
    run.say(
        json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "Accepted it.", "session_id": conversation,
        "usage": {"input_tokens": 100, "output_tokens": 20}}),
    );
    run.exit(0);
    assert_eq!(factory.job(&job).await.state, TeamJobState::Done);
    factory.stop().await;
}
