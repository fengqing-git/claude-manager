//! Accounts held without an end, through the tools: one whose Claude Code was signed out, or
//! whose conversations hold too many MCP connections, takes no task, says so in `helpers` and
//! to the app, and takes its waiting tasks by itself once that ends. A run that fails for its
//! sign-in has the account read again.

use std::time::Duration;

use cm_proto::{Event, TeamJobState, TeamRestReason, TeamWaitReason};
use serde_json::json;

use super::{Fixture, fixture, result};
use crate::mcp::limits::MAX_CONNECTIONS;
use crate::team::listing::SIGN_IN_ENDED;
use crate::team::scheduler::health::SESSION_ROOM;
use crate::team::scheduler::plan::WorkerKey;

impl Fixture {
    fn sign_out(&self, account: cm_model::InstanceId) {
        self.linux.sign_in_ended.lock().unwrap().push(account);
    }

    fn sign_in(&self, account: cm_model::InstanceId) {
        self.linux
            .sign_in_ended
            .lock()
            .unwrap()
            .retain(|ended| *ended != account);
    }

    fn set_connections(&self, account: cm_model::InstanceId, open: usize) {
        self.linux.connections.lock().unwrap().insert(account, open);
    }

    /// Hands Lucky a task by name and returns its id.
    async fn delegated(&self) -> String {
        let (answer, is_error) = self
            .call(
                "delegate",
                json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login"}),
            )
            .await;
        assert!(!is_error, "{answer}");
        answer["job"].as_str().unwrap().to_owned()
    }

    /// Whether a run started within a moment.
    async fn has_run_started(&mut self) -> bool {
        tokio::time::timeout(Duration::from_millis(300), self.claudes.recv())
            .await
            .is_ok()
    }

    /// The last `team.rests` the windows heard.
    fn told_rests(
        events: &mut tokio::sync::broadcast::Receiver<Event>,
    ) -> Option<Vec<cm_proto::TeamWorkerRest>> {
        let mut told = None;
        while let Ok(event) = events.try_recv() {
            if let Event::TeamRests(rests) = event {
                told = Some(rests);
            }
        }
        told
    }
}

#[tokio::test]
async fn a_task_handed_to_a_signed_out_account_waits_and_starts_once_it_is_signed_in() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    fixture.only_lucky().await;
    fixture.sign_out(fixture.helper);
    let job = fixture.delegated().await;
    assert!(!fixture.has_run_started().await, "nothing starts there");
    let task = fixture.team.job(&job).unwrap();
    assert_eq!(
        task.state,
        TeamJobState::Queued,
        "it waits, it does not fail"
    );
    let waiting = task.waiting.unwrap();
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.rest, Some(TeamRestReason::SignInEnded));
    assert_eq!(waiting.until, None);

    let (answer, is_error) = fixture.call("helpers", json!({})).await;
    assert!(!is_error, "{answer}");
    let lucky = &answer["helpers"][0];
    assert_eq!(lucky["account"], "Lucky");
    assert_eq!(lucky["restReason"], "sign_in_ended", "{lucky}");
    assert_eq!(lucky["problem"], SIGN_IN_ENDED, "{lucky}");
    assert!(lucky.get("restingUntil").is_none(), "{lucky}");
    let (listed, _) = fixture.call("list_tasks", json!({})).await;
    assert!(
        listed["tasks"][0]["waiting"]
            .as_str()
            .is_some_and(|waiting| waiting.contains("signed out")),
        "{listed}"
    );

    let mut events = fixture.events.subscribe();
    fixture.sign_in(fixture.helper);
    fixture.team.sign_in_changed(fixture.helper, false).await;
    assert!(
        fixture.has_run_started().await,
        "signed in again, it starts by itself"
    );
    assert_eq!(
        Fixture::told_rests(&mut events),
        Some(Vec::new()),
        "the app hears Lucky takes tasks again"
    );
}

#[tokio::test]
async fn the_app_hears_of_a_sign_in_that_ended_with_no_end_and_after_timed_rests() {
    let fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let soon = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(10);
    fixture.team.rests.lock().unwrap().rest(
        WorkerKey::Account(fixture.other),
        soon,
        TeamRestReason::Quota,
    );
    fixture.sign_out(fixture.helper);
    fixture.team.sign_in_changed(fixture.helper, true).await;
    let rests = Fixture::told_rests(&mut events).expect("the windows hear of it");
    let shown: Vec<(&str, TeamRestReason, Option<jiff::Timestamp>)> = rests
        .iter()
        .map(|rest| (rest.name.as_str(), rest.reason, rest.until))
        .collect();
    assert_eq!(
        shown,
        [
            ("Other", TeamRestReason::Quota, Some(soon)),
            ("Lucky", TeamRestReason::SignInEnded, None),
        ]
    );
    assert_eq!(rests[1].helper, Some(fixture.helper));
}

#[tokio::test]
async fn signing_in_again_forgives_the_starts_that_failed_for_it() {
    let fixture = fixture().await;
    let lucky = WorkerKey::Account(fixture.helper);
    fixture
        .team
        .rests
        .lock()
        .unwrap()
        .failed(lucky.clone(), jiff::Timestamp::now());
    fixture.team.sign_in_changed(fixture.helper, true).await;
    assert!(
        fixture
            .team
            .rests
            .lock()
            .unwrap()
            .resting(jiff::Timestamp::now())
            .contains_key(&lucky),
        "signed out, it still rests"
    );
    fixture.team.sign_in_changed(fixture.helper, false).await;
    assert!(
        fixture
            .team
            .rests
            .lock()
            .unwrap()
            .resting(jiff::Timestamp::now())
            .is_empty()
    );
}

#[tokio::test]
async fn a_full_account_holds_a_delegated_task_until_a_connection_closes() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    fixture.only_lucky().await;
    let full = MAX_CONNECTIONS - SESSION_ROOM + 1;
    fixture.set_connections(fixture.helper, full);
    let job = fixture.delegated().await;
    assert!(!fixture.has_run_started().await);
    let waiting = fixture.team.job(&job).unwrap().waiting.unwrap();
    assert_eq!(
        (waiting.reason, waiting.rest),
        (
            TeamWaitReason::WorkerResting,
            Some(TeamRestReason::ConnectionsFull)
        )
    );
    let (answer, _) = fixture.call("helpers", json!({})).await;
    let lucky = &answer["helpers"][0];
    assert_eq!(lucky["restReason"], "connections_full", "{lucky}");
    assert_eq!(
        lucky["mcpConnections"],
        json!({"open": full, "limit": MAX_CONNECTIONS})
    );
    assert!(
        lucky["problem"]
            .as_str()
            .is_some_and(|problem| problem.contains("until some close")),
        "{lucky}"
    );
    let (listed, _) = fixture.call("list_tasks", json!({})).await;
    assert!(
        listed["tasks"][0]["waiting"]
            .as_str()
            .is_some_and(|waiting| waiting.contains("too many MCP connections")),
        "{listed}"
    );

    // Room frees, but only a connection of Lucky's closing has the scheduler look again.
    fixture.set_connections(fixture.helper, full - 1);
    fixture.team.connection_closed(fixture.other);
    assert!(!fixture.has_run_started().await);
    fixture.team.connection_closed(fixture.helper);
    assert!(
        fixture.has_run_started().await,
        "room for one more session: the task starts"
    );
}

#[tokio::test]
async fn a_run_that_fails_for_its_sign_in_has_the_account_read_again() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    assert!(fixture.linux.sign_in_rechecks.lock().unwrap().is_empty());
    claude
        .say(result(
            "Failed to authenticate: OAuth session expired and could not be refreshed",
            true,
        ))
        .await;
    claude.exit(1).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Failed)
        .await;
    assert_eq!(
        *fixture.linux.sign_in_rechecks.lock().unwrap(),
        [fixture.helper]
    );
}

#[tokio::test]
async fn the_accounts_status_tells_the_team_when_a_sign_in_ends_or_comes_back() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    fixture.team.follow_sign_ins();
    fixture.only_lucky().await;
    let mut events = fixture.events.subscribe();
    let lucky = fixture.helper;
    let status = move |is_ended: bool| {
        let mut status = cm_proto::InstanceStatus::stopped(jiff::Timestamp::now());
        status.signed_in_as = Some("seat@example.com".into());
        status.sign_in_ended = is_ended;
        Event::InstanceStatus(Box::new(cm_proto::StatusChanged {
            instance: lucky,
            status,
        }))
    };
    fixture.sign_out(fixture.helper);
    fixture.events.publish(status(true));
    let mut told = None;
    for _ in 0..200 {
        told = Fixture::told_rests(&mut events);
        if told.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let told = told.expect("the windows hear of it");
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].reason, TeamRestReason::SignInEnded);
    let job = fixture.delegated().await;
    assert!(!fixture.has_run_started().await);

    // The same status again is no news; signed in again, the task starts by itself.
    fixture.events.publish(status(true));
    fixture.sign_in(fixture.helper);
    fixture.events.publish(status(false));
    assert!(fixture.has_run_started().await);
    fixture.until(&job, |job| job.waiting.is_none()).await;
}
