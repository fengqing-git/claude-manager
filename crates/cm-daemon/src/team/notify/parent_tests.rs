//! The daemon naming a task's conversation itself: from the calling Claude Code's
//! registration or start, from a later call on an orphan, and from the main account's
//! transcripts; and what `wait` takes from the conversation's news.
#![cfg(unix)]

use cm_conversations::Registered;
use cm_instance::FoundDelegation;
use cm_proto::{TeamJobState, TeamNotificationKind};
use serde_json::json;

use crate::mcp::HubCaller;
use crate::team::delegate::Caller;
use crate::team::testing::FakeClaude;
use crate::team::tests::{Fixture, fixture, result};

const STARTED: &str = "0b5c7d2e-2222-4a5b-9c3d-00000000000a";
const NOW: &str = "0b5c7d2e-2222-4a5b-9c3d-00000000000b";
const OTHER: &str = "0b5c7d2e-2222-4a5b-9c3d-00000000000c";
const PID: u32 = 4242;

fn claude_process(fixture: &Fixture, session: Option<&str>) -> Caller {
    Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID,
            session: session.map(str::to_owned),
        }),
    )
}

fn register(fixture: &Fixture, pid: u32, session: &str) {
    fixture.linux.registered.lock().unwrap().push(Registered {
        pid,
        session: session.to_owned(),
        busy: true,
        desktop: false,
    });
}

/// Hands Lucky a task as `caller`; the run has read it.
async fn delegated_by(fixture: &mut Fixture, caller: &Caller) -> (String, FakeClaude) {
    let (answer, is_error) = fixture
        .call_as(
            caller,
            "delegate",
            json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    let mut claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(claude.read_input().await, "Fix the login test");
    (job, claude)
}

fn conversation(fixture: &Fixture, job: &str) -> Option<String> {
    fixture.team.job(job).and_then(|job| job.conversation)
}

#[tokio::test]
async fn a_task_is_born_with_the_conversation_its_claude_is_in_now() {
    let mut fixture = fixture().await;
    register(&fixture, PID + 1, OTHER);
    register(&fixture, PID, NOW);
    let caller = claude_process(&fixture, Some(STARTED));
    let (job, _claude) = delegated_by(&mut fixture, &caller).await;
    assert_eq!(
        conversation(&fixture, &job).as_deref(),
        Some(NOW),
        "the registration follows /clear, the start does not"
    );
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert_eq!(stored[0].parent_conversation.as_deref(), Some(NOW));
    // The app naming another one later changes nothing.
    let adopted = fixture.team.adopt(&job, fixture.main, OTHER).await.unwrap();
    assert_eq!(adopted.conversation.as_deref(), Some(NOW));
}

#[tokio::test]
async fn without_a_registration_the_session_it_started_with_is_taken() {
    let mut fixture = fixture().await;
    register(&fixture, PID + 1, OTHER);
    let caller = claude_process(&fixture, Some(STARTED));
    let (job, _claude) = delegated_by(&mut fixture, &caller).await;
    assert_eq!(conversation(&fixture, &job).as_deref(), Some(STARTED));
}

#[tokio::test]
async fn an_orphan_belongs_to_the_first_known_conversation_that_calls_on_it() {
    let mut fixture = fixture().await;
    // From a hub too old to say who called.
    let (job, _claude) = fixture.started(json!({})).await;
    assert_eq!(conversation(&fixture, &job), None);
    register(&fixture, PID, NOW);
    let caller = claude_process(&fixture, None);
    let (answer, is_error) = fixture
        .call_as(&caller, "wait", json!({"jobs": [job], "wait_ms": 0}))
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(conversation(&fixture, &job).as_deref(), Some(NOW));
    // A second conversation calling on it does not take it over.
    let elsewhere = Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID + 7,
            session: Some(OTHER.to_owned()),
        }),
    );
    let (answer, is_error) = fixture
        .call_as(&elsewhere, "pause", json!({"job": job}))
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(conversation(&fixture, &job).as_deref(), Some(NOW));
}

#[tokio::test]
async fn transcripts_name_the_conversations_of_orphans_once_in_a_while() {
    let mut fixture = fixture().await;
    let (orphan, _claude) = fixture.started(json!({})).await;
    register(&fixture, PID, NOW);
    let caller = claude_process(&fixture, None);
    let (known, _second) = delegated_by(&mut fixture, &caller).await;
    fixture.linux.delegations.lock().unwrap().extend([
        FoundDelegation {
            job: orphan.clone(),
            session: STARTED.to_owned(),
            is_ambiguous: false,
            is_desktop: false,
        },
        // Never asked for: a task that already has its conversation keeps it.
        FoundDelegation {
            job: known.clone(),
            session: OTHER.to_owned(),
            is_ambiguous: false,
            is_desktop: false,
        },
    ]);
    fixture.team.backfill(fixture.main).await;
    assert_eq!(
        *fixture.linux.searches.lock().unwrap(),
        [vec![orphan.clone()]]
    );
    assert_eq!(conversation(&fixture, &orphan).as_deref(), Some(STARTED));
    assert_eq!(conversation(&fixture, &known).as_deref(), Some(NOW));
    // Nothing left to look for: no second search.
    fixture.team.backfill(fixture.main).await;
    assert_eq!(fixture.linux.searches.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_same_orphans_are_not_searched_for_again_at_once() {
    let mut fixture = fixture().await;
    let (orphan, _claude) = fixture.started(json!({})).await;
    fixture.team.backfill(fixture.main).await;
    fixture.team.backfill(fixture.main).await;
    assert_eq!(*fixture.linux.searches.lock().unwrap(), [vec![orphan]]);
    // A stopped Linux is not asked at all, even for new orphans.
    let (_another, _second) = fixture.started(json!({})).await;
    fixture.linux.stopped.lock().unwrap().push(fixture.main);
    fixture.linux.searches.lock().unwrap().clear();
    fixture.team.backfill(fixture.main).await;
    assert!(fixture.linux.searches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn wait_hands_over_the_helpers_messages_for_its_own_conversation_at_once() {
    let mut fixture = fixture().await;
    register(&fixture, PID, NOW);
    let caller = claude_process(&fixture, None);
    let (job, claude) = delegated_by(&mut fixture, &caller).await;
    let waiting = {
        let team = std::sync::Arc::clone(&fixture.team);
        let caller = caller.clone();
        let job = job.clone();
        tokio::spawn(async move {
            crate::team::tools::call(
                &team,
                &caller,
                "wait",
                json!({"jobs": [job], "wait_ms": 40000}),
            )
            .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    fixture
        .team
        .message_main_account(&job, "Which API version?")
        .await
        .unwrap();
    let answer = tokio::time::timeout(std::time::Duration::from_secs(5), waiting)
        .await
        .expect("wait returns with the message")
        .unwrap();
    let body: serde_json::Value =
        serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["helperMessages"][0]["text"], "Which API version?");
    assert_eq!(body["helperMessages"][0]["job"], job.as_str());
    assert!(
        fixture.team.notifications().await.is_empty(),
        "read through wait, not sent again"
    );
    drop(claude);
}

#[tokio::test]
async fn another_conversation_waiting_leaves_the_news_where_it_belongs() {
    let mut fixture = fixture().await;
    register(&fixture, PID, NOW);
    let caller = claude_process(&fixture, None);
    let (job, claude) = delegated_by(&mut fixture, &caller).await;
    fixture
        .team
        .message_main_account(&job, "Blocked on the schema")
        .await
        .unwrap();
    claude.say(result("## Done", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let elsewhere = Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID + 7,
            session: Some(OTHER.to_owned()),
        }),
    );
    let (answer, is_error) = fixture
        .call_as(&elsewhere, "wait", json!({"jobs": [job], "wait_ms": 0}))
        .await;
    assert!(!is_error, "{answer}");
    assert!(answer.get("helperMessages").is_none(), "{answer}");
    let kinds: Vec<TeamNotificationKind> = fixture
        .team
        .notifications()
        .await
        .iter()
        .map(|notification| notification.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            TeamNotificationKind::Message,
            TeamNotificationKind::Finished
        ],
        "the task's own conversation still hears both"
    );
    // Its own conversation takes both: the message by wait, the end because it read it.
    let (answer, is_error) = fixture
        .call_as(&caller, "wait", json!({"jobs": [job], "wait_ms": 0}))
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["helperMessages"][0]["text"], "Blocked on the schema");
    assert!(fixture.team.notifications().await.is_empty());
}

#[tokio::test]
async fn any_team_call_of_its_own_conversation_takes_the_helpers_messages_with_their_time() {
    let mut fixture = fixture().await;
    register(&fixture, PID, NOW);
    let caller = claude_process(&fixture, None);
    let (job, claude) = delegated_by(&mut fixture, &caller).await;
    fixture
        .team
        .message_main_account(&job, "Which API version?")
        .await
        .unwrap();
    let sent = fixture.team.notifications().await[0].created_at;

    // Another conversation of the same account leaves them where they belong.
    let elsewhere = Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID + 7,
            session: Some(OTHER.to_owned()),
        }),
    );
    let (answer, is_error) = fixture.call_as(&elsewhere, "list_tasks", json!({})).await;
    assert!(!is_error, "{answer}");
    assert!(answer.get("helperMessages").is_none(), "{answer}");
    assert_eq!(fixture.team.notifications().await.len(), 1);

    let (answer, is_error) = fixture.call_as(&caller, "list_tasks", json!({})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["helperMessages"][0]["text"], "Which API version?");
    assert_eq!(answer["helperMessages"][0]["job"], job.as_str());
    assert_eq!(answer["helperMessages"][0]["sentAt"], sent.to_string());
    assert_eq!(answer["helperMessages"][0]["minutesAgo"], 0);
    assert!(
        fixture.team.notifications().await.is_empty(),
        "read with the answer, not typed in again"
    );
    let (answer, _) = fixture.call_as(&caller, "list_tasks", json!({})).await;
    assert!(
        answer.get("helperMessages").is_none(),
        "only once: {answer}"
    );
    drop(claude);
}

/// Claude Desktop's Code tab reports its Claude Code like this (`cmDesktop`).
fn register_desktop(fixture: &Fixture, pid: u32, session: &str) {
    fixture.linux.registered.lock().unwrap().push(Registered {
        pid,
        session: session.to_owned(),
        busy: false,
        desktop: true,
    });
}

fn from_desktop(fixture: &Fixture, job: &str) -> bool {
    fixture.team.job(job).is_some_and(|job| job.from_desktop)
}

#[tokio::test]
async fn a_task_handed_out_in_claude_desktop_says_so_from_birth() {
    let mut fixture = fixture().await;
    register_desktop(&fixture, PID, NOW);
    // Through Claude Manager's plugin, and the registration says so too.
    let plugin = claude_process(&fixture, Some(STARTED)).in_desktop(true);
    let (job, _claude) = delegated_by(&mut fixture, &plugin).await;
    assert_eq!(conversation(&fixture, &job).as_deref(), Some(NOW));
    assert!(from_desktop(&fixture, &job));
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert!(stored[0].parent_desktop, "kept across restarts");

    // Its registration alone tells, even through another connection.
    let registered_only = claude_process(&fixture, None);
    let (second, _second) = delegated_by(&mut fixture, &registered_only).await;
    assert!(from_desktop(&fixture, &second));

    // The plugin's connection alone tells, when Linux cannot say which process it is.
    let unknown = Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID + 9,
            session: Some(OTHER.to_owned()),
        }),
    )
    .in_desktop(true);
    let (third, _third) = delegated_by(&mut fixture, &unknown).await;
    assert_eq!(conversation(&fixture, &third).as_deref(), Some(OTHER));
    assert!(from_desktop(&fixture, &third));

    // A terminal's Claude Code is not.
    register(&fixture, PID + 1, OTHER);
    let terminal = Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID + 1,
            session: None,
        }),
    );
    let (fourth, _fourth) = delegated_by(&mut fixture, &terminal).await;
    assert!(!from_desktop(&fixture, &fourth));
}

#[tokio::test]
async fn an_orphan_found_by_the_plugins_tool_name_is_claude_desktops() {
    let mut fixture = fixture().await;
    let (orphan, _claude) = fixture.started(json!({})).await;
    fixture
        .linux
        .delegations
        .lock()
        .unwrap()
        .push(FoundDelegation {
            job: orphan.clone(),
            session: STARTED.to_owned(),
            is_ambiguous: false,
            is_desktop: true,
        });
    fixture.team.backfill(fixture.main).await;
    assert_eq!(conversation(&fixture, &orphan).as_deref(), Some(STARTED));
    assert!(from_desktop(&fixture, &orphan));
}

#[tokio::test]
async fn claude_desktop_takes_how_its_tasks_ended_with_any_team_call() {
    let mut fixture = fixture().await;
    register_desktop(&fixture, PID, NOW);
    let plugin = claude_process(&fixture, Some(NOW)).in_desktop(true);
    let (job, claude) = delegated_by(&mut fixture, &plugin).await;
    fixture
        .team
        .message_main_account(&job, "Which API version?")
        .await
        .unwrap();
    claude
        .say(result("## Done\nThe login test passes.", false))
        .await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;

    // The same conversation taken up in a terminal takes the message only: the app can type
    // the rest there.
    register(&fixture, PID + 5, NOW);
    let session = Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID + 5,
            session: None,
        }),
    );
    let (answer, is_error) = fixture.call_as(&session, "helpers", json!({})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["helperMessages"][0]["text"], "Which API version?");
    assert!(answer.get("taskUpdates").is_none(), "{answer}");
    let kinds: Vec<TeamNotificationKind> = fixture
        .team
        .notifications()
        .await
        .iter()
        .map(|notification| notification.kind)
        .collect();
    assert_eq!(kinds, [TeamNotificationKind::Finished]);

    // Claude Desktop's call takes the rest, with where the task stands and when it ended.
    let (answer, is_error) = fixture.call_as(&plugin, "list_tasks", json!({})).await;
    assert!(!is_error, "{answer}");
    let update = &answer["taskUpdates"][0];
    assert_eq!(update["job"], job.as_str(), "{answer}");
    assert_eq!(update["kind"], "finished");
    assert_eq!(update["state"], "review");
    assert_eq!(update["title"], "Fix login");
    assert!(
        update["text"]
            .as_str()
            .unwrap()
            .contains("The login test passes.")
    );
    assert!(update["sentAt"].is_string() && update["minutesAgo"] == 0);
    assert!(answer.get("helperMessages").is_none());
    assert!(
        fixture.team.notifications().await.is_empty(),
        "heard there, so neither the app nor a background review tells it again"
    );
    let (answer, _) = fixture.call_as(&plugin, "list_tasks", json!({})).await;
    assert!(answer.get("taskUpdates").is_none(), "only once: {answer}");
}

#[tokio::test]
async fn another_conversation_in_claude_desktop_leaves_the_news_where_it_belongs() {
    let mut fixture = fixture().await;
    register_desktop(&fixture, PID, NOW);
    let plugin = claude_process(&fixture, None).in_desktop(true);
    let (job, claude) = delegated_by(&mut fixture, &plugin).await;
    claude.say(result("## Done", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    register_desktop(&fixture, PID + 3, OTHER);
    let elsewhere = Caller::new(
        fixture.main,
        fixture.repo.join("src"),
        Some(HubCaller {
            pid: PID + 3,
            session: None,
        }),
    )
    .in_desktop(true);
    let (answer, is_error) = fixture.call_as(&elsewhere, "list_tasks", json!({})).await;
    assert!(!is_error, "{answer}");
    assert!(answer.get("taskUpdates").is_none(), "{answer}");
    assert_eq!(fixture.team.notifications().await.len(), 1);
}
